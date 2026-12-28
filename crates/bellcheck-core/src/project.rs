//! Loading a scan target into memory: Rust source files and `Cargo.lock` files.
//!
//! Rules read only the in-memory `Project`. They never touch the filesystem.

use std::fs;
use std::path::{Path, PathBuf};

use semver::Version;

use crate::config::SuppressionConfig;
use crate::model::LockInfo;
use crate::Error;

/// A parsed Rust source file.
#[derive(Debug)]
pub struct SourceFile {
    /// Full path on disk.
    pub path: PathBuf,
    /// Path relative to the scanned root, used in findings.
    pub relative_path: PathBuf,
    /// Parsed syntax tree with source spans.
    pub ast: syn::File,
    /// Source text, used to read `// bellcheck: allow(...)` comments.
    pub text: String,
}

/// Everything the rules read. Pure data.
#[derive(Debug)]
pub struct Project {
    /// Canonical path of the scanned root.
    pub root: PathBuf,
    /// Parsed Rust source files, sorted by path.
    pub files: Vec<SourceFile>,
    /// `Cargo.lock` files with their `soroban-sdk` versions.
    ///
    /// Holds the nearest `Cargo.lock` (at or above the scanned path) when one
    /// exists. Otherwise, for a directory target, holds every `Cargo.lock`
    /// found under the target (per-crate fallback).
    pub locks: Vec<LockInfo>,
    /// True when `locks` came from the per-crate fallback, not a nearest lockfile.
    pub per_crate_locks: bool,
    /// stellar-cli version given by `--stellar-cli` or detected by the CLI.
    pub stellar_cli_version: Option<Version>,
    /// `.rs` files that could not be read as UTF-8 or parsed, as text notes.
    pub skipped_files: Vec<String>,
    /// Suppression entries from `bellcheck.toml`, or an empty config.
    pub config: SuppressionConfig,
}

impl Project {
    /// Load every `.rs` file under `root` and the `Cargo.lock` files.
    ///
    /// `root` may be a file or a directory. `stellar_cli_version` is supplied by
    /// the caller; this function does not run processes.
    pub fn load(root: &Path, stellar_cli_version: Option<Version>) -> Result<Project, Error> {
        if !root.exists() {
            return Err(Error::NotFound {
                path: root.to_path_buf(),
            });
        }
        let root = root.canonicalize().map_err(|source| Error::Io {
            path: root.to_path_buf(),
            source,
        })?;

        let mut candidates = Vec::new();
        if root.is_file() {
            if root.extension().is_some_and(|ext| ext == "rs") {
                candidates.push(root.clone());
            }
        } else {
            collect_files(&root, |name| name.ends_with(".rs"), &mut candidates)?;
        }
        candidates.sort();

        let mut files = Vec::new();
        let mut skipped_files = Vec::new();
        for path in candidates {
            let relative_path = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
            let bytes = fs::read(&path).map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?;
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => {
                    skipped_files.push(format!("{} (not UTF-8)", display_relative(&relative_path)));
                    continue;
                }
            };
            match syn::parse_file(&text) {
                Ok(ast) => files.push(SourceFile {
                    path,
                    relative_path,
                    ast,
                    text,
                }),
                Err(err) => {
                    let line = err.span().start().line;
                    skipped_files.push(format!(
                        "{} (parse error near line {line})",
                        display_relative(&relative_path)
                    ));
                }
            }
        }

        let (locks, per_crate_locks) = match find_lockfile(&root) {
            Some(path) => (vec![load_lock(&path)?], false),
            None if root.is_dir() => (find_crate_locks(&root)?, true),
            None => (Vec::new(), false),
        };

        let config = SuppressionConfig::load(&root)?;

        Ok(Project {
            root,
            files,
            locks,
            per_crate_locks,
            stellar_cli_version,
            skipped_files,
            config,
        })
    }
}

/// Render a relative path with forward slashes for reports.
pub fn display_relative(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Collect files under `dir` whose name passes `wanted`, skipping build output and hidden directories.
fn collect_files(
    dir: &Path,
    wanted: fn(&str) -> bool,
    out: &mut Vec<PathBuf>,
) -> Result<(), Error> {
    let entries = fs::read_dir(dir).map_err(|source| Error::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| Error::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let file_type = entry.file_type().map_err(|source| Error::Io {
            path: entry.path(),
            source,
        })?;
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if file_type.is_dir() {
            if matches!(name.as_ref(), "target" | "node_modules" | "out") || name.starts_with('.') {
                continue;
            }
            collect_files(&entry.path(), wanted, out)?;
        } else if file_type.is_file() && wanted(&name) {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// Find the nearest `Cargo.lock`: the scanned root first, then each parent directory.
fn find_lockfile(root: &Path) -> Option<PathBuf> {
    let start = if root.is_file() { root.parent()? } else { root };
    for dir in start.ancestors() {
        let candidate = dir.join("Cargo.lock");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Load every `Cargo.lock` under `root`, sorted by path.
///
/// Used when there is no lockfile at or above the scanned path. Build output
/// and hidden directories are skipped, like the source walk.
fn find_crate_locks(root: &Path) -> Result<Vec<LockInfo>, Error> {
    let mut paths = Vec::new();
    collect_files(root, |name| name == "Cargo.lock", &mut paths)?;
    paths.sort();
    paths.iter().map(|path| load_lock(path)).collect()
}

/// Read a lockfile and collect the distinct `soroban-sdk` versions.
fn load_lock(path: &Path) -> Result<LockInfo, Error> {
    let lockfile = cargo_lock::Lockfile::load(path).map_err(|err| Error::Lockfile {
        path: path.to_path_buf(),
        message: err.to_string(),
    })?;
    let mut soroban_sdk_versions: Vec<Version> = lockfile
        .packages
        .iter()
        .filter(|package| package.name.as_str() == "soroban-sdk")
        .map(|package| package.version.clone())
        .collect();
    soroban_sdk_versions.sort();
    soroban_sdk_versions.dedup();
    Ok(LockInfo {
        path: path.to_path_buf(),
        soroban_sdk_versions,
    })
}
