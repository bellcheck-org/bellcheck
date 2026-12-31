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

#[test]
fn sarif_encodes_artifact_paths_without_changing_regions() {
    let cases = [
        ("contracts/plain/lib.rs", "contracts/plain/lib.rs"),
        (
            "contracts/a #1?/café%20.rs",
            "contracts/a%20%231%3F/caf%C3%A9%2520.rs",
        ),
        (r"contracts\a #1\lib.rs", "contracts/a%20%231/lib.rs"),
        ("contracts/literal%20.rs", "contracts/literal%2520.rs"),
        ("a+b:@.rs", "a%2Bb%3A%40.rs"),
    ];

    for (path, expected) in cases {
        let mut report = sample_report();
        report.findings[0].location.as_mut().unwrap().file = PathBuf::from(path);
        let value: serde_json::Value =
            serde_json::from_str(&render(Format::Sarif, &report).unwrap()).unwrap();
        let physical = &value["runs"][0]["results"][0]["locations"][0]["physicalLocation"];
        assert_eq!(physical["artifactLocation"]["uri"], expected, "{path}");
        assert_eq!(
            physical["region"],
            serde_json::json!({
                "startLine": 11,
                "startColumn": 38,
                "endLine": 11,
                "endColumn": 40,
            })
        );
    }
}

#[cfg(unix)]
#[test]
fn sarif_preserves_non_utf8_path_bytes() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let mut report = sample_report();
    report.findings[0].location.as_mut().unwrap().file =
        PathBuf::from(OsStr::from_bytes(b"contracts/\xff.rs"));
    let value: serde_json::Value =
        serde_json::from_str(&render(Format::Sarif, &report).unwrap()).unwrap();
    assert_eq!(
        value["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]
            ["uri"],
        "contracts/%FF.rs"
    );
}

#[test]
fn sarif_omits_locations_when_finding_has_none() {
    let mut report = sample_report();
    report.findings[0].location = None;
    let value: serde_json::Value =
        serde_json::from_str(&render(Format::Sarif, &report).unwrap()).unwrap();
    assert!(value["runs"][0]["results"][0].get("locations").is_none());
}

#[test]
fn html_escapes_untrusted_fields_and_filters_source_links() {
    let mut report = sample_report();
    report.target.value = "<script>alert(1)</script>".into();
    report.notes.push("a & b".into());
    let finding = &mut report.findings[0];
    finding.source_urls.push("javascript:alert(1)".into());
    finding.message = "<img onerror='oops'>".into();
    let html = render(Format::parse("html").unwrap(), &report).unwrap();
    assert!(html.contains("&lt;script&gt;"));
    assert!(html.contains("a &amp; b"));
    assert!(!html.contains("<img"));
    assert!(!html.contains("javascript:"));
    assert!(html.contains("href=\"https://example.org/bell\""));
    assert!(html.contains("lib.rs:11:38"));
    assert!(html.contains("Key by to.address()"));
    assert!(html.contains("Scanned code is never built"));
    assert!(html.ends_with("</html>\n"));
}
