//! Core model, project loading and Protocol 28/30 migration rules for Bellcheck.

pub mod config;
pub mod fix;
pub mod flow;
pub mod model;
pub mod project;
pub mod rules;
pub mod scan;
pub mod syn_util;

use std::path::PathBuf;

pub use config::{apply_suppressions, SuppressionConfig, SuppressionSummary, CONFIG_FILE_NAME};
pub use fix::{apply_fixes, FixEdit, FixOptions, FixReport};
pub use flow::ProjectAnalysis;
pub use model::{
    Confidence, Finding, Location, RuleMeta, ScanReport, Severity, Target, KNOWN_LIMITS,
};
pub use project::{Project, SourceFile};
pub use scan::{build_report, scan, sort_findings, ScanOptions};

/// Errors from loading or scanning a project.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The scanned path does not exist.
    #[error("path not found: {path}")]
    NotFound {
        /// The path that was not found.
        path: PathBuf,
    },
    /// A file or directory could not be read.
    #[error("I/O error at {path}: {source}")]
    Io {
        /// The path that failed.
        path: PathBuf,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A `Cargo.lock` file could not be parsed.
    #[error("invalid Cargo.lock at {path}: {message}")]
    Lockfile {
        /// The lockfile that failed.
        path: PathBuf,
        /// The parser message.
        message: String,
    },
    /// A `bellcheck.toml` file could not be parsed.
    #[error("invalid bellcheck.toml at {path}: {message}")]
    Config {
        /// The config file that failed.
        path: PathBuf,
        /// The parser message.
        message: String,
    },
}
