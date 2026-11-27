//! Pure, I/O-free auditing engine for Tomet repositories and versioned artifacts.
//!
//! This crate operates solely on in-memory [`TreeSnapshot`]s and never touches the
//! filesystem or spawns subprocesses.

pub mod audit;
pub mod diff;
pub mod snapshot;

pub use audit::{AuditReport, Finding, FindingKind, audit_snapshots};
pub use diff::{BumpKind, DiffFinding, diff_vocabularies, required_bump};
pub use snapshot::{ArtifactKind, TreeSnapshot, VersionedArtifact, parse_artifact_path};
