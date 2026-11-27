//! In-memory file tree snapshots and versioned artifact path classification.

use std::collections::BTreeMap;

/// The kind of versioned Tomet artifact identified by its filename suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArtifactKind {
    /// `*@<version>.vocabulary.tmt`
    Vocabulary,
    /// `*@<version>.blueprint.ctmt`
    BlueprintCtmt,
    /// `*@<version>.blueprint.tmt`
    BlueprintTmt,
}

/// A versioned artifact entry discovered inside a [`TreeSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionedArtifact<'a> {
    /// Normalized `/` relative path within the snapshot.
    pub path: &'a str,
    /// Artifact kind derived from the filename suffix.
    pub kind: ArtifactKind,
    /// Stem name before `@<version>` (e.g. `writ` for `writ@0.1.0.vocabulary.tmt`).
    pub name: &'a str,
    /// Raw version string after `@` and before the artifact suffix.
    pub version_str: &'a str,
    /// Raw file bytes.
    pub bytes: &'a [u8],
}

/// An in-memory snapshot of a repository tree, mapping normalized `/` relative
/// paths to raw file bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeSnapshot {
    files: BTreeMap<String, Vec<u8>>,
}

impl TreeSnapshot {
    /// Creates an empty snapshot.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a file into the snapshot, normalizing `\` separators and
    /// stripping any leading `./` or `/`.
    pub fn insert(&mut self, path: impl AsRef<str>, bytes: impl Into<Vec<u8>>) {
        let normalized = normalize_path(path.as_ref());
        self.files.insert(normalized, bytes.into());
    }

    /// Returns the raw bytes for `path` if present in the snapshot.
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        let normalized = normalize_path(path);
        self.files.get(&normalized).map(Vec::as_slice)
    }

    /// Returns all files in the snapshot, ordered by normalized path.
    pub fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }

    /// Iterates over all versioned artifacts (`*@<ver>.vocabulary.tmt`,
    /// `*@<ver>.blueprint.ctmt`, `*@<ver>.blueprint.tmt`) in the snapshot.
    pub fn versioned_artifacts(&self) -> impl Iterator<Item = VersionedArtifact<'_>> {
        self.files.iter().filter_map(|(path, bytes)| {
            let (kind, name, version_str) = parse_artifact_path(path)?;
            Some(VersionedArtifact {
                path: path.as_str(),
                kind,
                name,
                version_str,
                bytes: bytes.as_slice(),
            })
        })
    }
}

/// Parses a relative path into `(ArtifactKind, stem_name, version_str)` if its
/// filename matches `*@<version>.vocabulary.tmt`, `*@<version>.blueprint.ctmt`,
/// or `*@<version>.blueprint.tmt`.
///
/// Unversioned files (those without `@` in the stem or without a recognized
/// suffix) return `None`.
pub fn parse_artifact_path(path: &str) -> Option<(ArtifactKind, &str, &str)> {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let (stem, kind) = if let Some(s) = file_name.strip_suffix(".vocabulary.tmt") {
        (s, ArtifactKind::Vocabulary)
    } else if let Some(s) = file_name.strip_suffix(".blueprint.ctmt") {
        (s, ArtifactKind::BlueprintCtmt)
    } else {
        let s = file_name.strip_suffix(".blueprint.tmt")?;
        (s, ArtifactKind::BlueprintTmt)
    };

    let (name, version_str) = stem.rsplit_once('@')?;
    Some((kind, name, version_str))
}

fn normalize_path(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    let mut s = replaced.as_str();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    s = s.trim_start_matches('/');
    s.to_string()
}
