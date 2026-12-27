//! Report writers for Bellcheck: HTML, text, JSON and SARIF 2.1.0.

pub mod html;
pub mod json;
pub mod sarif;
pub mod text;

use bellcheck_core::ScanReport;

/// Output format for a scan report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Plain text for a terminal.
    Text,
    /// `ScanReport` serialized as JSON.
    Json,
    /// SARIF 2.1.0 for code scanning tools.
    Sarif,
    /// Standalone HTML document.
    Html,
}

impl Format {
    /// Parse a format name from the command line.
    pub fn parse(value: &str) -> Option<Format> {
        match value {
            "html" => Some(Format::Html),
            "text" => Some(Format::Text),
            "json" => Some(Format::Json),
            "sarif" => Some(Format::Sarif),
            _ => None,
        }
    }
}

/// Render a report in the chosen format. The output ends with a newline.
pub fn render(format: Format, report: &ScanReport) -> Result<String, serde_json::Error> {
    match format {
        Format::Html => Ok(html::render(report)),
        Format::Text => Ok(text::render(report)),
        Format::Json => json::render(report),
        Format::Sarif => sarif::render(report),
    }
}
