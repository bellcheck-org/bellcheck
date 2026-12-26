//! Human-readable text report writer.

use std::fmt::Write as _;

use bellcheck_core::ScanReport;

/// Render the report as plain text for a terminal.
pub fn render(report: &ScanReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{} {}", report.tool.name, report.tool.version);
    let _ = writeln!(out, "Target: {}", report.target.value);
    let _ = writeln!(
        out,
        "Scanned {} file(s) at {}",
        report.summary.files_scanned, report.started_at
    );

    if report.findings.is_empty() {
        let _ = writeln!(out, "\nNo findings.");
    }

    let mut current_file: Option<String> = None;
    for finding in &report.findings {
        let file = finding
            .location
            .as_ref()
            .map(|location| location.file.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| "<project>".to_string());
        if current_file.as_deref() != Some(file.as_str()) {
            let _ = writeln!(out, "\n{file}");
            current_file = Some(file);
        }
        let place = match &finding.location {
            Some(location) => format!(" (line {}, column {})", location.line, location.column),
            None => String::new(),
        };
        let _ = writeln!(
            out,
            "  {}[{}] {} confidence{}: {}",
            finding.severity, finding.rule_id, finding.confidence, place, finding.message
        );
        let _ = writeln!(out, "    fix: {}", finding.fix_hint);
        for url in &finding.source_urls {
            let _ = writeln!(out, "    source: {url}");
        }
    }

    let summary = &report.summary;
    let _ = writeln!(
        out,
        "\nSummary: {} finding(s): {} error(s), {} warning(s), {} info in {} file(s)",
        summary.findings_total,
        summary.findings_by_severity.error,
        summary.findings_by_severity.warn,
        summary.findings_by_severity.info,
        summary.files_scanned
    );

    if !report.notes.is_empty() {
        let _ = writeln!(out, "\nNotes:");
        for note in &report.notes {
            let _ = writeln!(out, "  - {note}");
        }
    }

    if !report.limits.is_empty() {
        let _ = writeln!(out, "\nLimits:");
        for limit in &report.limits {
            let _ = writeln!(out, "  - {limit}");
        }
    }

    out
}
