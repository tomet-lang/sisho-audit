//! Integration tests for the `sisho-audit` CLI binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("sisho-audit-test-{prefix}-{pid}-{id}"));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_sisho-audit")
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .output()
        .expect("execute sisho-audit")
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("execute git");
    assert!(
        output.status.success(),
        "git {:?} failed:\nstdout: {}\nstderr: {}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_git_repo(dir: &Path) {
    git(dir, &["init", "-b", "main"]);
    git(dir, &["config", "user.name", "Test User"]);
    git(dir, &["config", "user.email", "test@example.com"]);
}

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(full, content).expect("write file");
}

fn vocab(ns: &str, ver: &str, body: &str) -> String {
    format!("::vocabulary({ns}, version: \"{ver}\")\n{body}")
}

#[test]
fn clean_initial_repo_no_base_and_with_main_base() {
    let dir = TempDir::new("clean-init");
    init_git_repo(dir.path());
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"A note\"))\n"),
    );

    let p = dir.path().to_str().unwrap();

    // Before any commit, default auto-base has no HEAD -> clean (exit 0).
    let out = run_cli(&["check", p]);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("sisho-audit: OK (no findings)"),
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );

    // Explicit --no-base -> exit 0.
    let out_no_base = run_cli(&["check", p, "--no-base"]);
    assert_eq!(out_no_base.status.code(), Some(0));

    // Commit to main and check against main -> exit 0.
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "initial"]);

    let out_main = run_cli(&["check", p, "--base", "main"]);
    assert_eq!(out_main.status.code(), Some(0));
}

#[test]
fn modified_immutable_vocabulary_fails_exit_1() {
    let dir = TempDir::new("immutable-mod");
    init_git_repo(dir.path());
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"A note\"))\n"),
    );
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "release 0.1.0"]);

    git(dir.path(), &["checkout", "-b", "feat/edit"]);
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"Tampered\"))\n"),
    );

    let p = dir.path().to_str().unwrap();
    let out = run_cli(&["check", p]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("ImmutableModified"), "stdout: {stdout}");
    assert!(
        stdout.contains("vocab/demo@0.1.0.vocabulary.tmt"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("sisho-audit: 1 finding(s)"),
        "stdout: {stdout}"
    );
}

#[test]
fn deleted_immutable_vocabulary_fails_exit_1() {
    let dir = TempDir::new("immutable-del");
    init_git_repo(dir.path());
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"A note\"))\n"),
    );
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "release 0.1.0"]);

    git(dir.path(), &["checkout", "-b", "feat/delete"]);
    fs::remove_file(dir.path().join("vocab/demo@0.1.0.vocabulary.tmt")).unwrap();

    let p = dir.path().to_str().unwrap();
    let out = run_cli(&["check", p, "--base", "main"]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("ImmutableDeleted"), "stdout: {stdout}");
}

#[test]
fn valid_semver_bumps_pass_exit_0() {
    let dir = TempDir::new("valid-bump");
    init_git_repo(dir.path());
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"A note\"))\n"),
    );
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "release 0.1.0"]);

    git(dir.path(), &["checkout", "-b", "feat/add-element"]);
    // In 0.1.x, patch (0.1.1) allows additive changes.
    write_file(
        dir.path(),
        "vocab/demo@0.1.1.vocabulary.tmt",
        &vocab(
            "demo",
            "0.1.1",
            "::element(note: (about: \"A note\"))\n::element(tip: (about: \"A tip\"))\n",
        ),
    );

    let p = dir.path().to_str().unwrap();
    let out = run_cli(&["check", p, "--base", "main"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn invalid_semver_bump_fails_exit_1() {
    let dir = TempDir::new("invalid-bump");
    init_git_repo(dir.path());
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab(
            "demo",
            "0.1.0",
            "::element(note: (about: \"A note\"))\n::element(tip: (about: \"A tip\"))\n",
        ),
    );
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "release 0.1.0"]);

    git(dir.path(), &["checkout", "-b", "feat/remove-element"]);
    // Removing an element is breaking in 0.1.x -> requires 0.2.0, not 0.1.1.
    write_file(
        dir.path(),
        "vocab/demo@0.1.1.vocabulary.tmt",
        &vocab("demo", "0.1.1", "::element(note: (about: \"A note\"))\n"),
    );

    let p = dir.path().to_str().unwrap();
    let out = run_cli(&["check", p, "--base", "main"]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("VersionBumpTooSmall"), "stdout: {stdout}");
}

#[test]
fn header_mismatch_fails_exit_1() {
    let dir = TempDir::new("header-mismatch");
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab("wrong", "0.1.0", "::element(note: (about: \"A note\"))\n"),
    );

    let p = dir.path().to_str().unwrap();
    let out = run_cli(&["check", p]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("HeaderMismatch"), "stdout: {stdout}");
}

#[test]
fn json_output_format_clean_and_dirty() {
    let dir = TempDir::new("json-out");
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"A note\"))\n"),
    );
    let p = dir.path().to_str().unwrap();

    let clean_out = run_cli(&["check", p, "--json"]);
    assert_eq!(clean_out.status.code(), Some(0));
    let clean_json: serde_json::Value =
        serde_json::from_slice(&clean_out.stdout).expect("valid JSON");
    assert_eq!(clean_json["clean"], true);
    assert_eq!(clean_json["findings"].as_array().unwrap().len(), 0);

    // Introduce a header mismatch
    write_file(
        dir.path(),
        "vocab/bad@0.1.0.vocabulary.tmt",
        &vocab("bad", "0.2.0", "::element(note: (about: \"A note\"))\n"),
    );
    let dirty_out = run_cli(&["check", p, "--json"]);
    assert_eq!(dirty_out.status.code(), Some(1));
    let dirty_json: serde_json::Value =
        serde_json::from_slice(&dirty_out.stdout).expect("valid JSON");
    assert_eq!(dirty_json["clean"], false);
    let findings = dirty_json["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["kind"], "HeaderMismatch");
    assert_eq!(findings[0]["path"], "vocab/bad@0.1.0.vocabulary.tmt");
    assert!(findings[0]["message"].as_str().is_some());
}

#[test]
fn base_dir_comparison_detects_immutability_and_passes_when_unchanged() {
    let base = TempDir::new("base-dir");
    let cand = TempDir::new("cand-dir");

    let content = vocab("demo", "0.1.0", "::element(note: (about: \"A note\"))\n");
    write_file(base.path(), "demo@0.1.0.vocabulary.tmt", &content);
    write_file(cand.path(), "demo@0.1.0.vocabulary.tmt", &content);

    let out_clean = run_cli(&[
        "check",
        cand.path().to_str().unwrap(),
        "--base-dir",
        base.path().to_str().unwrap(),
    ]);
    assert_eq!(out_clean.status.code(), Some(0));

    write_file(
        cand.path(),
        "demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"Changed\"))\n"),
    );
    let out_dirty = run_cli(&[
        "check",
        cand.path().to_str().unwrap(),
        "--base-dir",
        base.path().to_str().unwrap(),
    ]);
    assert_eq!(out_dirty.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out_dirty.stdout).contains("ImmutableModified"));
}

#[test]
fn subdirectory_of_git_repo_resolves_relative_paths() {
    let dir = TempDir::new("subdir-git");
    init_git_repo(dir.path());
    write_file(
        dir.path(),
        "schemas/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"A note\"))\n"),
    );
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "initial"]);

    git(dir.path(), &["checkout", "-b", "feat/sub"]);
    write_file(
        dir.path(),
        "schemas/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"Edited\"))\n"),
    );

    let sub = dir.path().join("schemas");
    let out = run_cli(&["check", sub.to_str().unwrap(), "--base", "main", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(json["findings"][0]["kind"], "ImmutableModified");
    assert_eq!(json["findings"][0]["path"], "demo@0.1.0.vocabulary.tmt");
}

#[test]
fn invalid_args_and_missing_path_exit_2() {
    // Conflicting flags -> clap exits with 2
    let conflict = run_cli(&["check", ".", "--base", "main", "--no-base"]);
    assert_eq!(conflict.status.code(), Some(2));

    // Non-existent target path -> runtime error exits with 2
    let missing = run_cli(&["check", "/nonexistent/sisho-audit-does-not-exist"]);
    assert_eq!(missing.status.code(), Some(2));

    // --base on a non-git directory -> runtime error exits with 2
    let plain_dir = TempDir::new("not-git");
    let non_git = run_cli(&[
        "check",
        plain_dir.path().to_str().unwrap(),
        "--base",
        "main",
    ]);
    assert_eq!(non_git.status.code(), Some(2));
}

#[test]
fn sisho_extension_info_emits_valid_json_and_exits_0() {
    let out = run_cli(&["--sisho-extension-info"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let info: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(info["schema_version"], 1);
    assert_eq!(info["word"], "audit");
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        info["about"],
        "Audit Tomet repositories and versioned artifacts"
    );
    assert_eq!(info["capabilities"]["board_pane"], true);
}

#[test]
fn sisho_board_pane_clean_repo_emits_passing_pane_and_exits_0() {
    let dir = TempDir::new("board-pane-clean");
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"A note\"))\n"),
    );

    let out = run_cli(&["--sisho-board-pane", dir.path().to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let pane: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(pane["schema_version"], 1);
    assert_eq!(pane["title"], "Schema & Version Audit");
    assert_eq!(pane["gauge"]["percent"], 100);
    let items = pane["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "Audit");
    assert_eq!(items[0]["value"], "0 findings");
    assert_eq!(items[0]["status"], "pass");
}

#[test]
fn sisho_board_pane_with_findings_still_exits_0_and_reports_failures() {
    let dir = TempDir::new("board-pane-dirty");
    write_file(
        dir.path(),
        "vocab/bad@0.1.0.vocabulary.tmt",
        &vocab("bad", "0.2.0", "::element(note: (about: \"A note\"))\n"),
    );

    let out = run_cli(&["--sisho-board-pane", dir.path().to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let pane: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(pane["title"], "Schema & Version Audit");
    assert_eq!(pane["gauge"]["percent"], 80);
    let items = pane["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["label"], "HeaderMismatch");
    assert_eq!(items[0]["value"], "vocab/bad@0.1.0.vocabulary.tmt");
    assert_eq!(items[0]["status"], "fail");
    assert!(
        items[0]["detail"]
            .as_str()
            .unwrap()
            .contains("HeaderMismatch")
    );
}

#[test]
fn sisho_board_pane_defaults_to_current_directory() {
    let dir = TempDir::new("board-pane-default-cwd");
    write_file(
        dir.path(),
        "vocab/demo@0.1.0.vocabulary.tmt",
        &vocab("demo", "0.1.0", "::element(note: (about: \"A note\"))\n"),
    );

    let out = Command::new(bin())
        .arg("--sisho-board-pane")
        .current_dir(dir.path())
        .output()
        .expect("execute sisho-audit");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let pane: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    assert_eq!(pane["title"], "Schema & Version Audit");
    assert_eq!(pane["items"][0]["status"], "pass");
}

#[test]
fn no_args_exits_2() {
    let out = run_cli(&[]);
    assert_eq!(out.status.code(), Some(2));
}
