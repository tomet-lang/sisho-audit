//! Formatting and printing of audit reports.

use std::io::Write;

use anyhow::Result;
use serde::Serialize;
use sisho_audit_core::{AuditReport, Finding};

/// JSON payload emitted when `--sisho-extension-info` is passed.
#[derive(Serialize)]
struct SishoExtensionInfo {
    schema_version: u32,
    word: &'static str,
    version: &'static str,
    about: &'static str,
    capabilities: SishoExtensionCapabilities,
}

/// Capability flags reported in `--sisho-extension-info`.
#[derive(Serialize)]
struct SishoExtensionCapabilities {
    tui: bool,
    interactive: bool,
    json: bool,
}

/// JSON output envelope emitted when `--json` is passed.
#[derive(Serialize)]
struct JsonReport<'a> {
    clean: bool,
    findings: &'a [Finding],
}

/// Writes the Sisho extension metadata JSON object to `writer`.
pub fn write_extension_info<W: Write>(writer: &mut W) -> Result<()> {
    let info = SishoExtensionInfo {
        schema_version: 1,
        word: "audit",
        version: env!("CARGO_PKG_VERSION"),
        about: "Audit Tomet repositories and versioned artifacts",
        capabilities: SishoExtensionCapabilities {
            tui: false,
            interactive: false,
            json: true,
        },
    };
    serde_json::to_writer_pretty(&mut *writer, &info)?;
    writeln!(writer)?;
    Ok(())
}

/// Writes `report` to `writer` in either JSON or human-readable form.
pub fn write_report<W: Write>(writer: &mut W, report: &AuditReport, json: bool) -> Result<()> {
    if json {
        let payload = JsonReport {
            clean: report.is_clean(),
            findings: &report.findings,
        };
        serde_json::to_writer_pretty(&mut *writer, &payload)?;
        writeln!(writer)?;
        return Ok(());
    }

    if report.is_clean() {
        writeln!(writer, "sisho-audit: OK (no findings)")?;
        return Ok(());
    }

    for finding in &report.findings {
        writeln!(
            writer,
            "[{:?}] {}: {}",
            finding.kind, finding.path, finding.message
        )?;
    }
    writeln!(writer, "sisho-audit: {} finding(s)", report.findings.len())?;
    Ok(())
}
