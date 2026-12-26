//! JSON report writer.

use bellcheck_core::ScanReport;

/// Serialize the report as pretty-printed JSON with a trailing newline.
pub fn render(report: &ScanReport) -> Result<String, serde_json::Error> {
    let mut out = serde_json::to_string_pretty(report)?;
    out.push('\n');
    Ok(out)
}
