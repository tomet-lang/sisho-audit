//! Layer 1: Pure conversion from [`AuditReport`] to Sisho Board [`BoardPane`].
//!
//! This crate performs no filesystem I/O, spawns no subprocesses, and has no
//! terminal UI dependencies.

use sisho_audit_core::{AuditReport, Finding, FindingKind};
use sisho_board_sdk::{BoardGauge, BoardItem, BoardPane, BoardStatus};

/// Title displayed for the audit pane in `sisho-board`.
pub const BOARD_PANE_TITLE: &str = "Schema & Version Audit";

/// Builds a [`BoardPane`] representation from an [`AuditReport`].
pub fn build_board_pane(report: &AuditReport) -> BoardPane {
    let pane = BoardPane::new(BOARD_PANE_TITLE).with_gauge(build_gauge(report));

    if report.findings.is_empty() {
        return pane
            .add_item(
                BoardItem::new("Audit", "0 findings")
                    .with_status(BoardStatus::Pass)
                    .with_detail(
                        "All checked versioned artifacts passed immutability, header, vocabulary, and SemVer rules.",
                    ),
            )
            .with_summary("0 findings — all checked artifacts passed.");
    }

    let mut error_count = 0usize;
    let mut warning_count = 0usize;
    let mut items = Vec::with_capacity(report.findings.len());

    for finding in &report.findings {
        let status = finding_status(finding.kind);
        match status {
            BoardStatus::Fail => error_count += 1,
            BoardStatus::Warn => warning_count += 1,
            BoardStatus::Pass | BoardStatus::Info => {}
        }
        items.push(finding_to_item(finding, status));
    }

    let summary = format!(
        "{} finding(s): {} error(s), {} warning(s).",
        report.findings.len(),
        error_count,
        warning_count,
    );

    pane.with_items(items).with_summary(summary)
}

fn build_gauge(report: &AuditReport) -> BoardGauge {
    if report.is_clean() {
        BoardGauge::new("Audit Health", 100)
    } else {
        let penalty = report.findings.len().saturating_mul(20).min(100) as u8;
        BoardGauge::new("Audit Health", 100 - penalty)
    }
}

fn finding_status(kind: FindingKind) -> BoardStatus {
    match kind {
        FindingKind::ImmutableModified
        | FindingKind::ImmutableDeleted
        | FindingKind::InvalidPathOrVersion
        | FindingKind::ParseError
        | FindingKind::MissingHeader
        | FindingKind::HeaderMismatch
        | FindingKind::InvalidVocabulary
        | FindingKind::VersionBumpTooSmall => BoardStatus::Fail,
    }
}

fn finding_kind_label(kind: FindingKind) -> &'static str {
    match kind {
        FindingKind::ImmutableModified => "ImmutableModified",
        FindingKind::ImmutableDeleted => "ImmutableDeleted",
        FindingKind::InvalidPathOrVersion => "InvalidPathOrVersion",
        FindingKind::ParseError => "ParseError",
        FindingKind::MissingHeader => "MissingHeader",
        FindingKind::HeaderMismatch => "HeaderMismatch",
        FindingKind::InvalidVocabulary => "InvalidVocabulary",
        FindingKind::VersionBumpTooSmall => "VersionBumpTooSmall",
    }
}

fn finding_to_item(finding: &Finding, status: BoardStatus) -> BoardItem {
    let kind_label = finding_kind_label(finding.kind);
    BoardItem::new(kind_label, finding.path.as_str())
        .with_status(status)
        .with_detail(format!(
            "{kind_label} in `{}`\n\n{}",
            finding.path, finding.message
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_report_builds_passing_pane_with_100_percent_gauge() {
        let report = AuditReport::default();
        let pane = build_board_pane(&report);

        assert_eq!(pane.title, "Schema & Version Audit");
        assert_eq!(pane.gauge, Some(BoardGauge::new("Audit Health", 100)));
        assert_eq!(pane.items.len(), 1);
        assert_eq!(pane.items[0].label, "Audit");
        assert_eq!(pane.items[0].value, "0 findings");
        assert_eq!(pane.items[0].status, BoardStatus::Pass);
        assert!(pane.items[0].detail.is_some());
        assert_eq!(
            pane.summary.as_deref(),
            Some("0 findings — all checked artifacts passed.")
        );
    }

    #[test]
    fn report_with_findings_builds_fail_items_and_summary() {
        let report = AuditReport {
            findings: vec![
                Finding {
                    kind: FindingKind::ImmutableModified,
                    path: "vocab/demo@0.1.0.vocabulary.tmt".to_string(),
                    message:
                        "released versioned artifact `vocab/demo@0.1.0.vocabulary.tmt` was modified"
                            .to_string(),
                },
                Finding {
                    kind: FindingKind::VersionBumpTooSmall,
                    path: "vocab/demo@0.1.1.vocabulary.tmt".to_string(),
                    message: "breaking change requires minor bump to 0.2.0".to_string(),
                },
            ],
        };

        let pane = build_board_pane(&report);

        assert_eq!(pane.title, "Schema & Version Audit");
        assert_eq!(pane.gauge, Some(BoardGauge::new("Audit Health", 60)));
        assert_eq!(pane.items.len(), 2);

        assert_eq!(pane.items[0].label, "ImmutableModified");
        assert_eq!(pane.items[0].value, "vocab/demo@0.1.0.vocabulary.tmt");
        assert_eq!(pane.items[0].status, BoardStatus::Fail);
        let detail0 = pane.items[0].detail.as_deref().unwrap();
        assert!(detail0.contains("ImmutableModified"));
        assert!(detail0.contains("vocab/demo@0.1.0.vocabulary.tmt"));
        assert!(detail0.contains("was modified"));

        assert_eq!(pane.items[1].label, "VersionBumpTooSmall");
        assert_eq!(pane.items[1].value, "vocab/demo@0.1.1.vocabulary.tmt");
        assert_eq!(pane.items[1].status, BoardStatus::Fail);

        assert_eq!(
            pane.summary.as_deref(),
            Some("2 finding(s): 2 error(s), 0 warning(s).")
        );
    }

    #[test]
    fn gauge_clamps_to_zero_for_many_findings() {
        let findings = (0..7)
            .map(|i| Finding {
                kind: FindingKind::ParseError,
                path: format!("vocab/bad{i}@0.1.0.vocabulary.tmt"),
                message: "parse error".to_string(),
            })
            .collect();
        let report = AuditReport { findings };

        let pane = build_board_pane(&report);
        assert_eq!(pane.gauge, Some(BoardGauge::new("Audit Health", 0)));
        assert_eq!(pane.items.len(), 7);
        assert_eq!(
            pane.summary.as_deref(),
            Some("7 finding(s): 7 error(s), 0 warning(s).")
        );
    }
}
