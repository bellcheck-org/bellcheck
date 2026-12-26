//! Snapshot tests for the text, JSON and SARIF writers.

use std::path::PathBuf;

use bellcheck_core::model::{SeverityCounts, Summary, Target, ToolInfo, SCHEMA_VERSION};
use bellcheck_core::{Confidence, Finding, Location, RuleMeta, ScanReport, Severity};
use bellcheck_report::{render, Format};

fn sample_report() -> ScanReport {
    let meta = RuleMeta {
        id: "BELL001",
        slug: "muxed-storage-key",
        title: "MuxedAddress used as a storage key",
        severity: Severity::Error,
        confidence: Confidence::High,
        caps: &["CAP-84"],
        source_urls: &["https://example.org/bell"],
        rationale: "A muxed contract address cannot be a storage key.",
        fix_hint: "Key by to.address() and publish to.id() in events.",
    };
    let location = Location {
        file: PathBuf::from("fixtures/contracts/bell001_broken/src/lib.rs"),
        line: 11,
        column: 38,
        end_line: 11,
        end_column: 40,
    };
    let finding = Finding::from_meta(
        &meta,
        Some(location),
        "`to` is a MuxedAddress and is used as a storage key",
    );
    ScanReport {
        schema_version: SCHEMA_VERSION,
        tool: ToolInfo { name: "bellcheck".to_string(), version: "0.1.0".to_string() },
        target: Target { kind: "path".to_string(), value: "fixtures".to_string() },
        started_at: "2026-12-26T20:00:00Z".to_string(),
        findings: vec![finding],
        summary: Summary {
            files_scanned: 4,
            findings_total: 1,
            findings_by_severity: SeverityCounts { error: 1, warn: 0, info: 0 },
            findings_by_rule: [("BELL001".to_string(), 1)].into_iter().collect(),
        },
        notes: vec![
            "BELL005: stellar-cli version not checked (not found on PATH and --stellar-cli not given)."
                .to_string(),
        ],
        limits: vec!["Scanned code is never built or run.".to_string()],
    }
}

#[test]
fn text_report() {
    let rendered = render(Format::Text, &sample_report()).unwrap();
    insta::assert_snapshot!("text", rendered);
}

#[test]
fn json_report() {
    let rendered = render(Format::Json, &sample_report()).unwrap();
    insta::assert_snapshot!("json", rendered);
}

#[test]
fn sarif_report() {
    let rendered = render(Format::Sarif, &sample_report()).unwrap();
    insta::assert_snapshot!("sarif", rendered);
}
