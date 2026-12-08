//! Core auditing engine operating on in-memory [`TreeSnapshot`]s.

use std::collections::BTreeMap;

use serde::Serialize;
use tomet_ast::Document;
use tomet_semantics::vocabulary::{Vocabulary, entry_problems_in};
use tomet_type::Version;

use crate::diff::{BumpKind, diff_vocabularies, required_bump};
use crate::snapshot::{ArtifactKind, TreeSnapshot, VersionedArtifact};

/// Classification of an audit rule violation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum FindingKind {
    /// A released versioned artifact present in `base` was modified in `candidate`.
    ImmutableModified,
    /// A released versioned artifact present in `base` was deleted or renamed in `candidate`.
    ImmutableDeleted,
    /// A versioned artifact path has an invalid name or non-stable version (e.g. prerelease/build).
    InvalidPathOrVersion,
    /// A versioned artifact failed UTF-8 decoding or Tomet AST parsing.
    ParseError,
    /// A versioned artifact is missing its required header declaration or version.
    MissingHeader,
    /// A versioned artifact's header name or version does not match its filename.
    HeaderMismatch,
    /// A vocabulary contains invalid entries or shadows `std` builtins / reserved names.
    InvalidVocabulary,
    /// A new vocabulary version's SemVer bump is too small for its semantic changes.
    VersionBumpTooSmall,
}

/// A single audit finding for a specific file path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// Rule category that was violated.
    pub kind: FindingKind,
    /// Normalized `/` relative path of the offending artifact.
    pub path: String,
    /// Human-readable explanation of the violation.
    pub message: String,
}

/// Aggregated result of auditing a candidate snapshot against an optional base snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AuditReport {
    /// All findings discovered during the audit.
    pub findings: Vec<Finding>,
}

impl AuditReport {
    /// Returns `true` when no audit violations were found.
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }
}

struct ParsedVocabulary {
    path: String,
    namespace: String,
    version: Version,
    vocab: Vocabulary,
}

/// Audits `candidate` against an optional `base` snapshot.
///
/// Enforces:
/// 1. Immutability of versioned artifacts already present in `base`.
/// 2. Path, header, and version consistency for every versioned artifact in `candidate`.
/// 3. Vocabulary validity (`entry_problems_in` and `shadowed_builtins`).
/// 4. SemVer bump rules for newly added vocabulary versions.
pub fn audit_snapshots(base: Option<&TreeSnapshot>, candidate: &TreeSnapshot) -> AuditReport {
    let mut findings = Vec::new();

    if let Some(base_snap) = base {
        check_immutability(base_snap, candidate, &mut findings);
    }

    let mut candidate_vocabs = Vec::new();
    for artifact in candidate.versioned_artifacts() {
        if let Some(parsed) = validate_candidate_artifact(artifact, &mut findings) {
            candidate_vocabs.push(parsed);
        }
    }

    check_vocabulary_semver_bumps(base, &candidate_vocabs, &mut findings);

    AuditReport { findings }
}

fn check_immutability(base: &TreeSnapshot, candidate: &TreeSnapshot, findings: &mut Vec<Finding>) {
    for artifact in base.versioned_artifacts() {
        match candidate.get(artifact.path) {
            None => findings.push(Finding {
                kind: FindingKind::ImmutableDeleted,
                path: artifact.path.to_string(),
                message: format!(
                    "released versioned artifact `{}` was deleted or renamed",
                    artifact.path
                ),
            }),
            Some(cand_bytes) if cand_bytes != artifact.bytes => findings.push(Finding {
                kind: FindingKind::ImmutableModified,
                path: artifact.path.to_string(),
                message: format!(
                    "released versioned artifact `{}` was modified",
                    artifact.path
                ),
            }),
            Some(_) => {}
        }
    }
}

fn parse_stable_version(raw: &str) -> Option<Version> {
    let ver = Version::parse(raw)?;
    if ver.is_prerelease() || ver.build().is_some() {
        return None;
    }
    Some(ver)
}

fn validate_candidate_artifact(
    artifact: VersionedArtifact<'_>,
    findings: &mut Vec<Finding>,
) -> Option<ParsedVocabulary> {
    if artifact.name.is_empty() {
        findings.push(Finding {
            kind: FindingKind::InvalidPathOrVersion,
            path: artifact.path.to_string(),
            message: "artifact filename is missing a stem name before `@`".to_string(),
        });
        return None;
    }

    let Some(path_ver) = parse_stable_version(artifact.version_str) else {
        findings.push(Finding {
            kind: FindingKind::InvalidPathOrVersion,
            path: artifact.path.to_string(),
            message: format!(
                "invalid or non-stable version `{}` in filename (prerelease and build metadata are not allowed)",
                artifact.version_str
            ),
        });
        return None;
    };

    let Ok(src) = std::str::from_utf8(artifact.bytes) else {
        findings.push(Finding {
            kind: FindingKind::ParseError,
            path: artifact.path.to_string(),
            message: "file is not valid UTF-8".to_string(),
        });
        return None;
    };

    match artifact.kind {
        ArtifactKind::Vocabulary => {
            let doc = match tomet_ast_parser::parse_document(src) {
                Ok(doc) => doc,
                Err(err) => {
                    findings.push(Finding {
                        kind: FindingKind::ParseError,
                        path: artifact.path.to_string(),
                        message: format!("parse error: {err}"),
                    });
                    return None;
                }
            };
            validate_vocabulary_doc(artifact, &path_ver, &doc, findings)
        }
        ArtifactKind::BlueprintCtmt => {
            let doc = match tomet_ast_parser::parse_data_document(src) {
                Ok(doc) => doc,
                Err(err) => {
                    findings.push(Finding {
                        kind: FindingKind::ParseError,
                        path: artifact.path.to_string(),
                        message: format!("parse error: {err}"),
                    });
                    return None;
                }
            };
            check_blueprint_header(&doc, artifact, &path_ver, findings);
            None
        }
        ArtifactKind::BlueprintTmt => {
            let doc = match tomet_ast_parser::parse_document(src) {
                Ok(doc) => doc,
                Err(err) => {
                    findings.push(Finding {
                        kind: FindingKind::ParseError,
                        path: artifact.path.to_string(),
                        message: format!("parse error: {err}"),
                    });
                    return None;
                }
            };
            check_blueprint_header(&doc, artifact, &path_ver, findings);
            None
        }
    }
}

fn validate_vocabulary_doc<B>(
    artifact: VersionedArtifact<'_>,
    path_ver: &Version,
    doc: &Document<B>,
    findings: &mut Vec<Finding>,
) -> Option<ParsedVocabulary> {
    let Some(hdr_ns) = tomet_attribute::document_vocabulary(doc) else {
        findings.push(Finding {
            kind: FindingKind::MissingHeader,
            path: artifact.path.to_string(),
            message: "vocabulary file is missing `::vocabulary(<namespace>, ...)` header"
                .to_string(),
        });
        return None;
    };

    let Some(hdr_ver) = tomet_attribute::document_vocabulary_version(doc) else {
        findings.push(Finding {
            kind: FindingKind::MissingHeader,
            path: artifact.path.to_string(),
            message: "vocabulary header is missing `version:`".to_string(),
        });
        return None;
    };

    if hdr_ns != artifact.name || hdr_ver != *path_ver {
        findings.push(Finding {
            kind: FindingKind::HeaderMismatch,
            path: artifact.path.to_string(),
            message: format!(
                "filename `{}` (`{}@{}`) does not match header `::vocabulary({}, version: \"{}\")`",
                artifact.path,
                artifact.name,
                path_ver.raw(),
                hdr_ns,
                hdr_ver.raw()
            ),
        });
        return None;
    }

    let mut has_vocab_errors = false;
    for (_, problem) in entry_problems_in(doc) {
        has_vocab_errors = true;
        findings.push(Finding {
            kind: FindingKind::InvalidVocabulary,
            path: artifact.path.to_string(),
            message: format!(
                "invalid {} `{}`: {}",
                problem.table.name(),
                problem.name,
                problem.reason
            ),
        });
    }

    let vocab = Vocabulary::from_file(doc)?;
    // `std` defines the built-in elements and attributes themselves, so shadowing
    // diagnostics against built-in names are expected for `std`.
    if hdr_ns != "std" {
        for (table, name) in vocab.shadowed_builtins() {
            has_vocab_errors = true;
            findings.push(Finding {
                kind: FindingKind::InvalidVocabulary,
                path: artifact.path.to_string(),
                message: format!(
                    "{} `{name}` shadows a built-in or reserved name",
                    table.name()
                ),
            });
        }
    }

    if has_vocab_errors {
        return None;
    }

    Some(ParsedVocabulary {
        path: artifact.path.to_string(),
        namespace: hdr_ns,
        version: path_ver.clone(),
        vocab,
    })
}

fn check_blueprint_header<B>(
    doc: &Document<B>,
    artifact: VersionedArtifact<'_>,
    path_ver: &Version,
    findings: &mut Vec<Finding>,
) {
    let Some(hdr_target) = tomet_attribute::document_blueprint(doc) else {
        findings.push(Finding {
            kind: FindingKind::MissingHeader,
            path: artifact.path.to_string(),
            message: "blueprint file is missing `::blueprint(<target>)` header".to_string(),
        });
        return;
    };

    if hdr_target != artifact.name {
        findings.push(Finding {
            kind: FindingKind::HeaderMismatch,
            path: artifact.path.to_string(),
            message: format!(
                "filename `{}` (`{}`) does not match header `::blueprint({})`",
                artifact.path, artifact.name, hdr_target
            ),
        });
        return;
    }

    if let Some(raw_ver) = tomet_attribute::document_version(doc)
        && Version::parse(&raw_ver).as_ref() != Some(path_ver)
    {
        findings.push(Finding {
            kind: FindingKind::HeaderMismatch,
            path: artifact.path.to_string(),
            message: format!(
                "filename `{}` (`{}@{}`) does not match header `::version({})`",
                artifact.path,
                artifact.name,
                path_ver.raw(),
                raw_ver
            ),
        });
    }
}

fn parse_base_vocabularies(base: &TreeSnapshot) -> Vec<(String, Version, Vocabulary)> {
    let mut out = Vec::new();
    for artifact in base.versioned_artifacts() {
        if artifact.kind != ArtifactKind::Vocabulary {
            continue;
        }
        let Some(ver) = parse_stable_version(artifact.version_str) else {
            continue;
        };
        let Ok(src) = std::str::from_utf8(artifact.bytes) else {
            continue;
        };
        let Ok(doc) = tomet_ast_parser::parse_document(src) else {
            continue;
        };
        if let Some(vocab) = Vocabulary::from_file(&doc) {
            out.push((vocab.namespace.clone(), ver, vocab));
        }
    }
    out
}

fn check_vocabulary_semver_bumps(
    base: Option<&TreeSnapshot>,
    candidate_vocabs: &[ParsedVocabulary],
    findings: &mut Vec<Finding>,
) {
    let mut by_ns: BTreeMap<String, Vec<(Version, Vocabulary)>> = BTreeMap::new();

    if let Some(base_snap) = base {
        for (ns, ver, vocab) in parse_base_vocabularies(base_snap) {
            by_ns.entry(ns).or_default().push((ver, vocab));
        }
    }

    for cv in candidate_vocabs {
        let entries = by_ns.entry(cv.namespace.clone()).or_default();
        if !entries.iter().any(|(v, _)| *v == cv.version) {
            entries.push((cv.version.clone(), cv.vocab.clone()));
        }
    }

    for cv in candidate_vocabs {
        let is_new = base.is_none_or(|b| b.get(&cv.path).is_none());
        if !is_new {
            continue;
        }

        let Some(versions) = by_ns.get(&cv.namespace) else {
            continue;
        };

        let Some((prev_ver, prev_vocab)) = versions
            .iter()
            .filter(|(v, _)| *v < cv.version)
            .max_by(|(a, _), (b, _)| a.cmp(b))
        else {
            continue;
        };

        let diffs = diff_vocabularies(prev_vocab, &cv.vocab);
        let max_level = diffs
            .iter()
            .map(|d| d.level)
            .max()
            .unwrap_or(BumpKind::Patch);

        if !required_bump(prev_ver, &cv.version, max_level) {
            let reasons: Vec<&str> = diffs
                .iter()
                .filter(|d| d.level == max_level)
                .map(|d| d.summary.as_str())
                .collect();
            findings.push(Finding {
                kind: FindingKind::VersionBumpTooSmall,
                path: cv.path.clone(),
                message: format!(
                    "vocabulary `{}` bump {} -> {} is too small for {:?} changes: {}",
                    cv.namespace,
                    prev_ver.raw(),
                    cv.version.raw(),
                    max_level,
                    reasons.join("; ")
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab_src(ns: &str, ver: &str, body: &str) -> Vec<u8> {
        format!("::vocabulary({ns}, version: \"{ver}\")\n{body}").into_bytes()
    }

    fn snap_with(entries: &[(&str, Vec<u8>)]) -> TreeSnapshot {
        let mut snap = TreeSnapshot::new();
        for (path, bytes) in entries {
            snap.insert(path, bytes.clone());
        }
        snap
    }

    #[test]
    fn immutable_unchanged_passes() {
        let v1 = vocab_src("demo", "0.1.0", "::element(note: (about: \"A note\"))\n");
        let base = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", v1.clone())]);
        let cand = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", v1)]);

        let report = audit_snapshots(Some(&base), &cand);
        assert!(report.is_clean(), "{:?}", report.findings);
    }

    #[test]
    fn immutable_modified_fails() {
        let v1 = vocab_src("demo", "0.1.0", "::element(note: (about: \"A note\"))\n");
        let v1_mod = vocab_src("demo", "0.1.0", "::element(note: (about: \"Modified\"))\n");
        let base = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", v1)]);
        let cand = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", v1_mod)]);

        let report = audit_snapshots(Some(&base), &cand);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].kind, FindingKind::ImmutableModified);
    }

    #[test]
    fn immutable_deleted_or_renamed_fails() {
        let v1 = vocab_src("demo", "0.1.0", "::element(note: (about: \"A note\"))\n");
        let base = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", v1.clone())]);
        let cand = snap_with(&[("vocab/renamed/demo@0.1.0.vocabulary.tmt", v1)]);

        let report = audit_snapshots(Some(&base), &cand);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.kind == FindingKind::ImmutableDeleted)
        );
    }

    #[test]
    fn header_namespace_mismatch_fails() {
        let src = vocab_src("other", "0.1.0", "::element(note: (about: \"A note\"))\n");
        let cand = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", src)]);

        let report = audit_snapshots(None, &cand);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].kind, FindingKind::HeaderMismatch);
    }

    #[test]
    fn header_version_mismatch_fails() {
        let src = vocab_src("demo", "0.2.0", "::element(note: (about: \"A note\"))\n");
        let cand = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", src)]);

        let report = audit_snapshots(None, &cand);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].kind, FindingKind::HeaderMismatch);
    }

    #[test]
    fn prerelease_in_filename_rejected() {
        let src = vocab_src("demo", "0.1.0-alpha.1", "");
        let cand = snap_with(&[("vocab/demo@0.1.0-alpha.1.vocabulary.tmt", src)]);

        let report = audit_snapshots(None, &cand);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].kind, FindingKind::InvalidPathOrVersion);
    }

    #[test]
    fn invalid_vocabulary_entry_and_shadowed_builtin_rejected() {
        let bad_entry = vocab_src("demo", "0.1.0", "::element(note: (bogus: 1))\n");
        let report_entry = audit_snapshots(
            None,
            &snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", bad_entry)]),
        );
        assert!(
            report_entry
                .findings
                .iter()
                .any(|f| f.kind == FindingKind::InvalidVocabulary)
        );

        let shadowed = vocab_src(
            "demo",
            "0.1.0",
            "::element(link: (about: \"shadows std\"))\n",
        );
        let report_shadow = audit_snapshots(
            None,
            &snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", shadowed)]),
        );
        assert!(
            report_shadow
                .findings
                .iter()
                .any(|f| f.kind == FindingKind::InvalidVocabulary)
        );
    }

    #[test]
    fn std_vocabulary_defining_builtin_callout_passes() {
        let std_src = vocab_src(
            "std",
            "0.1.0",
            "::element(callout: (about: \"Callout block\"))\n",
        );
        let cand = snap_with(&[("vocab/std@0.1.0.vocabulary.tmt", std_src)]);

        let report = audit_snapshots(None, &cand);
        assert!(report.is_clean(), "{:?}", report.findings);
    }

    #[test]
    fn blueprint_ctmt_and_tmt_header_consistency() {
        let valid_ctmt =
            b"::kind(blueprint)\n::blueprint(catasto)\n::version(0.1.0)\n\nname: <$string>\n"
                .to_vec();
        let bad_ver_tmt =
            b"::kind(blueprint)\n::blueprint(note)\n::version(0.2.0)\n\n=[ Body ]\n".to_vec();
        let cand = snap_with(&[
            ("bp/catasto@0.1.0.blueprint.ctmt", valid_ctmt),
            ("bp/note@0.1.0.blueprint.tmt", bad_ver_tmt),
        ]);

        let report = audit_snapshots(None, &cand);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].kind, FindingKind::HeaderMismatch);
        assert_eq!(report.findings[0].path, "bp/note@0.1.0.blueprint.tmt");
    }

    #[test]
    fn blueprint_without_version_header_passes() {
        let ctmt_no_ver = b"::kind(blueprint)\n::blueprint(catasto)\n\nname: <$string>\n".to_vec();
        let tmt_no_ver = b"::kind(blueprint)\n::blueprint(note)\n\n=[ Body ]\n".to_vec();
        let cand = snap_with(&[
            ("bp/catasto@0.1.0.blueprint.ctmt", ctmt_no_ver),
            ("bp/note@0.1.0.blueprint.tmt", tmt_no_ver),
        ]);

        let report = audit_snapshots(None, &cand);
        assert!(report.is_clean(), "{:?}", report.findings);
    }

    #[test]
    fn semver_0_1_0_to_0_1_1_removed_element_fails() {
        let v1 = vocab_src(
            "demo",
            "0.1.0",
            "::element(alpha: (about: \"A\"), beta: (about: \"B\"))\n",
        );
        let v2 = vocab_src("demo", "0.1.1", "::element(alpha: (about: \"A\"))\n");
        let base = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", v1.clone())]);
        let cand = snap_with(&[
            ("vocab/demo@0.1.0.vocabulary.tmt", v1),
            ("vocab/demo@0.1.1.vocabulary.tmt", v2),
        ]);

        let report = audit_snapshots(Some(&base), &cand);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].kind, FindingKind::VersionBumpTooSmall);
    }

    #[test]
    fn semver_0_1_0_to_0_2_0_removed_element_passes() {
        let v1 = vocab_src(
            "demo",
            "0.1.0",
            "::element(alpha: (about: \"A\"), beta: (about: \"B\"))\n",
        );
        let v2 = vocab_src("demo", "0.2.0", "::element(alpha: (about: \"A\"))\n");
        let base = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", v1.clone())]);
        let cand = snap_with(&[
            ("vocab/demo@0.1.0.vocabulary.tmt", v1),
            ("vocab/demo@0.2.0.vocabulary.tmt", v2),
        ]);

        let report = audit_snapshots(Some(&base), &cand);
        assert!(report.is_clean(), "{:?}", report.findings);
    }

    #[test]
    fn semver_0_1_0_to_0_1_1_new_element_passes() {
        let v1 = vocab_src("demo", "0.1.0", "::element(alpha: (about: \"A\"))\n");
        let v2 = vocab_src(
            "demo",
            "0.1.1",
            "::element(alpha: (about: \"A\"), beta: (about: \"B\"))\n",
        );
        let base = snap_with(&[("vocab/demo@0.1.0.vocabulary.tmt", v1.clone())]);
        let cand = snap_with(&[
            ("vocab/demo@0.1.0.vocabulary.tmt", v1),
            ("vocab/demo@0.1.1.vocabulary.tmt", v2),
        ]);

        let report = audit_snapshots(Some(&base), &cand);
        assert!(report.is_clean(), "{:?}", report.findings);
    }

    #[test]
    fn semver_1_0_0_to_1_0_1_new_element_fails() {
        let v1 = vocab_src("demo", "1.0.0", "::element(alpha: (about: \"A\"))\n");
        let v2 = vocab_src(
            "demo",
            "1.0.1",
            "::element(alpha: (about: \"A\"), beta: (about: \"B\"))\n",
        );
        let base = snap_with(&[("vocab/demo@1.0.0.vocabulary.tmt", v1.clone())]);
        let cand = snap_with(&[
            ("vocab/demo@1.0.0.vocabulary.tmt", v1),
            ("vocab/demo@1.0.1.vocabulary.tmt", v2),
        ]);

        let report = audit_snapshots(Some(&base), &cand);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].kind, FindingKind::VersionBumpTooSmall);
    }

    #[test]
    fn semver_1_0_0_to_1_1_0_new_element_passes() {
        let v1 = vocab_src("demo", "1.0.0", "::element(alpha: (about: \"A\"))\n");
        let v2 = vocab_src(
            "demo",
            "1.1.0",
            "::element(alpha: (about: \"A\"), beta: (about: \"B\"))\n",
        );
        let base = snap_with(&[("vocab/demo@1.0.0.vocabulary.tmt", v1.clone())]);
        let cand = snap_with(&[
            ("vocab/demo@1.0.0.vocabulary.tmt", v1),
            ("vocab/demo@1.1.0.vocabulary.tmt", v2),
        ]);

        let report = audit_snapshots(Some(&base), &cand);
        assert!(report.is_clean(), "{:?}", report.findings);
    }

    #[test]
    fn semver_1_0_0_to_1_0_1_about_prose_change_only_passes() {
        let v1 = vocab_src("demo", "1.0.0", "::element(alpha: (about: \"Old\"))\n");
        let v2 = vocab_src("demo", "1.0.1", "::element(alpha: (about: \"New\"))\n");
        let base = snap_with(&[("vocab/demo@1.0.0.vocabulary.tmt", v1.clone())]);
        let cand = snap_with(&[
            ("vocab/demo@1.0.0.vocabulary.tmt", v1),
            ("vocab/demo@1.0.1.vocabulary.tmt", v2),
        ]);

        let report = audit_snapshots(Some(&base), &cand);
        assert!(report.is_clean(), "{:?}", report.findings);
    }
}
