//! Core data model shared by rules, report writers and the CLI.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// JSON schema version of `ScanReport`. Bump it when a field changes meaning.
pub const SCHEMA_VERSION: u32 = 1;

/// Blind spots that every report lists.
pub const KNOWN_LIMITS: &[&str] = &[
    "In scan mode, Bellcheck reads Rust source and Cargo.lock only. JavaScript, Go and Python clients are not scanned.",
    "BELL001 and BELL003 use the value-flow engine. It follows locals, struct fields, helper returns and simple local macro_rules! macros inside the scanned tree. Generics, trait dispatch, unknown calls and attribute macros are not followed.",
    "BELL002, BELL002C and BELL004 work from syntax, names and types, and are review prompts, not proof of a bug. BELL003 is also a review prompt.",
    "Scanned code is never built or run.",
];

/// Severity of a finding. `Error` is the highest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warn,
    Error,
}

impl Severity {
    /// Lowercase name used in text and JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warn => "warn",
            Severity::Error => "error",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How sure the rule is that the flagged pattern is real. `High` is the most sure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    /// Lowercase name used in text and JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::Low => "low",
            Confidence::Medium => "medium",
            Confidence::High => "high",
        }
    }
}

impl fmt::Display for Confidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Static description of a rule. Rule metadata is data, not code.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct RuleMeta {
    /// Rule id, for example `BELL001`.
    pub id: &'static str,
    /// Short kebab-case name, for example `muxed-storage-key`.
    pub slug: &'static str,
    /// One-line title.
    pub title: &'static str,
    /// Default severity.
    pub severity: Severity,
    /// How sure the rule is about its findings.
    pub confidence: Confidence,
    /// Stellar CAPs the rule is based on.
    pub caps: &'static [&'static str],
    /// Official sources, most specific first.
    pub source_urls: &'static [&'static str],
    /// Why the flagged pattern is a problem.
    pub rationale: &'static str,
    /// What to do about a finding.
    pub fix_hint: &'static str,
}

/// A source range in a scanned file. Lines and columns are 1-based.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    /// File path relative to the scanned root, with forward slashes.
    pub file: PathBuf,
    /// First line of the range.
    pub line: u32,
    /// First column of the range.
    pub column: u32,
    /// Last line of the range.
    pub end_line: u32,
    /// Last column of the range.
    pub end_column: u32,
}

impl Location {
    /// Build a location from a span of a parsed file.
    pub fn from_span(file: impl Into<PathBuf>, span: proc_macro2::Span) -> Self {
        let start = span.start();
        let end = span.end();
        Location {
            file: file.into(),
            line: start.line as u32,
            column: (start.column + 1) as u32,
            end_line: end.line as u32,
            end_column: (end.column + 1) as u32,
        }
    }
}

/// One thing a rule found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Rule id, for example `BELL001`.
    pub rule_id: String,
    /// Severity copied from the rule metadata at report time.
    pub severity: Severity,
    /// Confidence copied from the rule metadata at report time.
    pub confidence: Confidence,
    /// Where the problem is. `None` for project-level findings.
    pub location: Option<Location>,
    /// Plain message that names the flagged code.
    pub message: String,
    /// What to do about it.
    pub fix_hint: String,
    /// Links to the official sources.
    pub source_urls: Vec<String>,
}

impl Finding {
    /// Build a finding from rule metadata, an optional location and a message.
    pub fn from_meta(
        meta: &RuleMeta,
        location: Option<Location>,
        message: impl Into<String>,
    ) -> Self {
        Finding {
            rule_id: meta.id.to_string(),
            severity: meta.severity,
            confidence: meta.confidence,
            location,
            message: message.into(),
            fix_hint: meta.fix_hint.to_string(),
            source_urls: meta
                .source_urls
                .iter()
                .map(|url| (*url).to_string())
                .collect(),
        }
    }
}

/// Name and version of the tool that made the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolInfo {
    /// Tool name.
    pub name: String,
    /// Tool version.
    pub version: String,
}

/// What was scanned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// Kind of target. Only `path` in the POC.
    pub kind: String,
    /// The path as given on the command line.
    pub value: String,
}

/// Finding counts per severity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeverityCounts {
    /// Number of error findings.
    pub error: usize,
    /// Number of warning findings.
    pub warn: usize,
    /// Number of info findings.
    pub info: usize,
}

/// Totals for a scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// Number of Rust source files that parsed.
    pub files_scanned: usize,
    /// Total number of findings.
    pub findings_total: usize,
    /// Findings per severity.
    pub findings_by_severity: SeverityCounts,
    /// Findings per rule id, sorted by id.
    pub findings_by_rule: BTreeMap<String, usize>,
}

/// The full result of one scan. Serialized as JSON as is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanReport {
    /// Schema version of this struct.
    pub schema_version: u32,
    /// Tool name and version.
    pub tool: ToolInfo,
    /// What was scanned.
    pub target: Target,
    /// RFC 3339 time supplied by the caller.
    pub started_at: String,
    /// Findings, sorted by file, line, column and rule id.
    pub findings: Vec<Finding>,
    /// Totals.
    pub summary: Summary,
    /// What was skipped or not checked.
    pub notes: Vec<String>,
    /// Known blind spots, always present.
    pub limits: Vec<String>,
}

/// The soroban-sdk versions found in a lockfile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockInfo {
    /// Path of the lockfile that was read.
    pub path: PathBuf,
    /// Distinct `soroban-sdk` versions, sorted.
    pub soroban_sdk_versions: Vec<semver::Version>,
}
