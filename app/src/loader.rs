//! Filesystem and git snapshot loaders for `tomet-audit`.

use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use tomet_audit_core::TreeSnapshot;

use crate::cli::CheckArgs;

const SKIP_DIRS: &[&str] = &[".git", ".jj", "target", "node_modules"];

/// Loads the optional `base` snapshot and required `candidate` snapshot for `check`.
pub fn load_snapshots(args: &CheckArgs) -> Result<(Option<TreeSnapshot>, TreeSnapshot)> {
    ensure_dir(&args.path, "target path")?;

    let in_git = is_git_repo(&args.path);

    let base = if args.no_base {
        None
    } else if let Some(base_dir) = &args.base_dir {
        ensure_dir(base_dir, "base directory")?;
        Some(load_directory_snapshot(base_dir)?)
    } else if let Some(rev) = &args.base {
        if !in_git {
            bail!(
                "--base requires `{}` to be inside a git repository",
                args.path.display()
            );
        }
        let commit = git_merge_base(&args.path, rev)?;
        Some(load_git_commit_snapshot(&args.path, &commit)?)
    } else if in_git {
        load_default_git_base(&args.path)?
    } else {
        None
    };

    let candidate = if in_git {
        load_git_worktree_snapshot(&args.path)?
    } else {
        load_directory_snapshot(&args.path)?
    };

    Ok((base, candidate))
}

fn ensure_dir(path: &Path, label: &str) -> Result<()> {
    if !path.exists() {
        bail!("{label} `{}` does not exist", path.display());
    }
    if !path.is_dir() {
        bail!("{label} `{}` is not a directory", path.display());
    }
    Ok(())
}

fn is_git_repo(path: &Path) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--show-toplevel"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn git_ref_exists(path: &Path, rev: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--verify", "--quiet", rev])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn git_merge_base(path: &Path, rev: &str) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["merge-base", rev, "HEAD"])
        .output()
        .with_context(|| format!("failed to run `git merge-base {rev} HEAD`"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "failed to resolve merge-base between `{rev}` and `HEAD`: {}",
            stderr.trim()
        );
    }

    let commit = String::from_utf8(output.stdout)
        .context("git merge-base output was not valid UTF-8")?
        .trim()
        .to_string();
    if commit.is_empty() {
        bail!("`git merge-base {rev} HEAD` returned an empty commit hash");
    }
    Ok(commit)
}

fn load_default_git_base(path: &Path) -> Result<Option<TreeSnapshot>> {
    if !git_ref_exists(path, "HEAD") {
        return Ok(None);
    }

    for candidate_ref in ["origin/main", "main"] {
        if git_ref_exists(path, candidate_ref) {
            if let Ok(commit) = git_merge_base(path, candidate_ref) {
                return Ok(Some(load_git_commit_snapshot(path, &commit)?));
            }
            return Ok(None);
        }
    }

    Ok(None)
}

fn load_git_commit_snapshot(repo_path: &Path, commit: &str) -> Result<TreeSnapshot> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["ls-tree", "-r", "-z", commit])
        .output()
        .with_context(|| format!("failed to run `git ls-tree` for commit `{commit}`"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("`git ls-tree` failed for `{commit}`: {}", stderr.trim());
    }

    let mut entries: Vec<(String, String)> = Vec::new();
    for record in output.stdout.split(|&b| b == 0) {
        if record.is_empty() {
            continue;
        }
        let record_str = std::str::from_utf8(record)
            .context("git ls-tree emitted a non-UTF-8 path")?;
        let Some((meta, rel_path)) = record_str.split_once('\t') else {
            bail!("unexpected git ls-tree record format: `{record_str}`");
        };
        let mut parts = meta.split(' ');
        let mode = parts.next().unwrap_or("");
        let kind = parts.next().unwrap_or("");
        let oid = parts.next().unwrap_or("");
        if kind != "blob" || mode == "120000" || mode == "160000" {
            continue;
        }
        entries.push((rel_path.to_string(), oid.to_string()));
    }

    let mut snapshot = TreeSnapshot::new();
    if entries.is_empty() {
        return Ok(snapshot);
    }

    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to spawn `git cat-file --batch`")?;

    let mut stdin = child
        .stdin
        .take()
        .context("failed to open stdin for `git cat-file --batch`")?;
    let stdout = child
        .stdout
        .take()
        .context("failed to open stdout for `git cat-file --batch`")?;
    let stderr = child
        .stderr
        .take()
        .context("failed to open stderr for `git cat-file --batch`")?;

    let entries_ref = &entries;
    let read_result: Result<()> = std::thread::scope(|scope| {
        let writer = scope.spawn(move || -> std::io::Result<()> {
            for (_, oid) in entries_ref {
                writeln!(stdin, "{oid}")?;
            }
            stdin.flush()?;
            drop(stdin);
            Ok(())
        });

        let mut reader = BufReader::new(stdout);
        let mut header = String::new();
        for (rel_path, oid) in &entries {
            header.clear();
            let n = reader.read_line(&mut header)?;
            if n == 0 {
                bail!("unexpected EOF from `git cat-file --batch` while reading `{oid}`");
            }
            let trimmed = header.trim_end_matches(['\r', '\n']);
            let mut parts = trimmed.split_whitespace();
            let _resp_oid = parts.next();
            let resp_type = parts.next().unwrap_or("");
            if resp_type == "missing" {
                bail!("git object `{oid}` for `{rel_path}` is missing");
            }
            let size_str = parts.next().with_context(|| {
                format!("unexpected `git cat-file --batch` header for `{oid}`: `{trimmed}`")
            })?;
            let size: usize = size_str.parse().with_context(|| {
                format!("invalid object size `{size_str}` from `git cat-file --batch`")
            })?;

            let mut buf = vec![0u8; size];
            reader.read_exact(&mut buf)?;
            let mut lf = [0u8; 1];
            reader.read_exact(&mut lf)?;

            snapshot.insert(rel_path, buf);
        }

        writer
            .join()
            .map_err(|_| anyhow::anyhow!("stdin writer thread panicked"))??;
        Ok(())
    });

    let mut err_buf = String::new();
    let _ = BufReader::new(stderr).read_to_string(&mut err_buf);
    let status = child.wait().context("failed to wait for `git cat-file`")?;

    read_result?;
    if !status.success() {
        bail!("`git cat-file --batch` failed: {}", err_buf.trim());
    }

    Ok(snapshot)
}

fn load_git_worktree_snapshot(repo_path: &Path) -> Result<TreeSnapshot> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["ls-files", "-co", "--exclude-standard", "-z"])
        .output()
        .with_context(|| format!("failed to run `git ls-files` in `{}`", repo_path.display()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("`git ls-files` failed: {}", stderr.trim());
    }

    let mut snapshot = TreeSnapshot::new();
    for raw_path in output.stdout.split(|&b| b == 0) {
        if raw_path.is_empty() {
            continue;
        }
        let rel_path = std::str::from_utf8(raw_path)
            .context("git ls-files emitted a non-UTF-8 path")?;
        let full_path = repo_path.join(rel_path);
        let meta = match fs::symlink_metadata(&full_path) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(e)
                    .with_context(|| format!("failed to stat `{}`", full_path.display()));
            }
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let bytes = fs::read(&full_path)
            .with_context(|| format!("failed to read `{}`", full_path.display()))?;
        snapshot.insert(rel_path, bytes);
    }

    Ok(snapshot)
}

fn load_directory_snapshot(root: &Path) -> Result<TreeSnapshot> {
    let mut snapshot = TreeSnapshot::new();
    walk_dir(root, "", &mut snapshot)?;
    Ok(snapshot)
}

fn walk_dir(dir: &Path, rel_prefix: &str, snapshot: &mut TreeSnapshot) -> Result<()> {
    let entries =
        fs::read_dir(dir).with_context(|| format!("failed to read directory `{}`", dir.display()))?;

    for entry in entries {
        let entry = entry.with_context(|| format!("failed to read entry in `{}`", dir.display()))?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }

        let name_os = entry.file_name();
        if file_type.is_dir() && should_skip_dir(&name_os) {
            continue;
        }

        let name = name_os.to_str().with_context(|| {
            format!(
                "non-UTF-8 filename in directory `{}`",
                entry.path().display()
            )
        })?;
        let rel_path = if rel_prefix.is_empty() {
            name.to_string()
        } else {
            format!("{rel_prefix}/{name}")
        };

        if file_type.is_dir() {
            walk_dir(&entry.path(), &rel_path, snapshot)?;
        } else if file_type.is_file() {
            let bytes = fs::read(entry.path())
                .with_context(|| format!("failed to read `{}`", entry.path().display()))?;
            snapshot.insert(rel_path, bytes);
        }
    }

    Ok(())
}

fn should_skip_dir(name: &OsStr) -> bool {
    name.to_str().is_some_and(|s| SKIP_DIRS.contains(&s))
}
