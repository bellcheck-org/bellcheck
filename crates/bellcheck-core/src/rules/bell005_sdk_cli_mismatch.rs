//! BELL005 sdk-cli-mismatch.
//!
//! Runs on the whole project and reports two things:
//!
//! 1. `Cargo.lock` contains soroban-sdk packages from more than one major line.
//! 2. The stellar-cli version is known and older than the soroban-sdk in the
//!    project needs. soroban-sdk v30 is built with `stellar contract build`
//!    from stellar-cli v30.0.0 or newer (the Bell guide recommends v30.0.1).
//!    soroban-sdk v28 needs stellar-cli v25.2.0 or newer.
//!
//! The stellar-cli version comes from the CLI layer (`--stellar-cli` or
//! `stellar --version`). The rule never runs processes or reads the network.

use std::path::{Path, PathBuf};

use semver::Version;

use crate::model::{Confidence, Finding, Location, LockInfo, RuleMeta, Severity};
use crate::project::Project;
use crate::rules::ProjectRule;

/// Metadata for BELL005.
pub const META: RuleMeta = RuleMeta {
    id: "BELL005",
    slug: "sdk-cli-mismatch",
    title: "soroban-sdk and stellar-cli versions do not match",
    severity: Severity::Error,
    confidence: Confidence::High,
    caps: &[],
    source_urls: &[
        "https://github.com/stellar/rs-soroban-sdk/releases/tag/v30.0.0",
        "https://docs.rs/soroban-sdk/30.0.0/soroban_sdk/_migrating/index.html",
        "https://github.com/stellar/rs-soroban-sdk/releases/tag/v28.0.0",
        "https://developers.stellar.org/docs/build/smart-contracts/getting-started/setup",
    ],
    rationale: "Dependencies on different soroban-sdk major lines do not share types, and a stellar-cli older than the soroban-sdk major cannot build the wasm.",
    fix_hint: "Align dependencies on one soroban-sdk major, or upgrade stellar-cli to the minimum version for your soroban-sdk.",
};

/// The minimum stellar-cli for one soroban-sdk major line.
///
/// Verified against the official release notes and guides on 26 December 2026.
/// Keep this table as data so a correction is one line.
struct CliRequirement {
    /// SDK major this row applies to. A row for 30 also covers every later major.
    sdk_major: u64,
    /// Minimum stellar-cli version.
    min_cli: &'static str,
    /// Current release the docs recommend, when it differs from the minimum.
    recommended_cli: Option<&'static str>,
    /// Why the minimum exists, in one sentence.
    note: &'static str,
}

const CLI_REQUIREMENTS: &[CliRequirement] = &[
    CliRequirement {
        sdk_major: 30,
        min_cli: "30.0.0",
        recommended_cli: Some("30.0.1"),
        note: "soroban-sdk v30 is built with `stellar contract build` from stellar-cli v30.0.0 or newer; the Bell upgrade guide recommends v30.0.1.",
    },
    CliRequirement {
        sdk_major: 28,
        min_cli: "25.2.0",
        recommended_cli: None,
        note: "soroban-sdk v28 is built with `stellar contract build` from stellar-cli v25.2.0 or newer (spec shaking v2).",
    },
];

/// The CLI requirement for an SDK major, if one is verified.
fn requirement_for(sdk_major: u64) -> Option<&'static CliRequirement> {
    let key = if sdk_major >= 30 { 30 } else { sdk_major };
    CLI_REQUIREMENTS.iter().find(|row| row.sdk_major == key)
}

/// BELL005: flags mixed soroban-sdk majors and a stellar-cli that is too old.
pub struct Bell005SdkCliMismatch;

impl ProjectRule for Bell005SdkCliMismatch {
    fn meta(&self) -> RuleMeta {
        META
    }

    fn check_project(&self, project: &Project, out: &mut Vec<Finding>) {
        // One finding per lockfile: the nearest Cargo.lock, or each crate
        // Cargo.lock when there is no root lockfile (per-crate fallback).
        for lock in &project.locks {
            check_lock(project, lock, out);
        }
    }
}

fn check_lock(project: &Project, lock: &LockInfo, out: &mut Vec<Finding>) {
    let versions = &lock.soroban_sdk_versions;
    if versions.is_empty() {
        return;
    }
    let file = display_lock_path(project, &lock.path);
    let location = || {
        Some(Location {
            file: PathBuf::from(&file),
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
        })
    };

    let mut majors: Vec<u64> = versions.iter().map(|version| version.major).collect();
    majors.sort_unstable();
    majors.dedup();

    // Check A: more than one soroban-sdk major line in Cargo.lock.
    if majors.len() > 1 {
        let list = versions
            .iter()
            .map(Version::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let mut finding = Finding::from_meta(
                &META,
                location(),
                format!(
                    "Cargo.lock contains soroban-sdk versions from more than one major line ({list}). Types and contract macros from different majors do not share types."
                ),
            );
        finding.fix_hint =
                "Align every direct and transitive dependency on one soroban-sdk major and regenerate Cargo.lock."
                    .to_string();
        out.push(finding);
    }

    // Check B: stellar-cli older than the highest soroban-sdk major needs.
    let highest_major = majors.iter().copied().max().unwrap_or(0);
    let (Some(requirement), Some(cli)) = (
        requirement_for(highest_major),
        project.stellar_cli_version.as_ref(),
    ) else {
        return;
    };
    let Ok(min_cli) = Version::parse(requirement.min_cli) else {
        return;
    };
    if *cli >= min_cli {
        return;
    }

    let mut finding = Finding::from_meta(
            &META,
            location(),
            format!(
                "stellar-cli {cli} is too old for soroban-sdk {highest_major}.x. {} A wasm build with an older CLI fails with: error: soroban-sdk requires stellar-cli v{}+ to build a contract",
                requirement.note, requirement.min_cli
            ),
        );
    finding.fix_hint = match requirement.recommended_cli {
            Some(recommended) => format!(
                "Upgrade stellar-cli to v{recommended} or newer (minimum v{}). See https://developers.stellar.org/docs/tools/cli",
                requirement.min_cli
            ),
            None => format!(
                "Upgrade stellar-cli to v{} or newer. See https://developers.stellar.org/docs/tools/cli",
                requirement.min_cli
            ),
        };
    out.push(finding);
}

fn display_lock_path(project: &Project, lock_path: &Path) -> String {
    lock_path
        .strip_prefix(&project.root)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| lock_path.to_string_lossy().replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn testdata(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("testdata")
            .join("bell005")
            .join(name)
    }

    fn version(text: &str) -> Option<Version> {
        Some(Version::parse(text).expect("valid version"))
    }

    fn run(project: &Project) -> Vec<Finding> {
        let mut out = Vec::new();
        Bell005SdkCliMismatch.check_project(project, &mut out);
        out
    }

    fn write_lock(dir: &Path, packages: &[(&str, &str)]) {
        let mut text = String::from("version = 4\n");
        for (name, package_version) in packages {
            text.push_str(&format!(
                "\n[[package]]\nname = \"{name}\"\nversion = \"{package_version}\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
            ));
        }
        fs::write(dir.join("Cargo.lock"), text).expect("write lockfile");
    }

    #[test]
    fn flags_two_soroban_sdk_majors() {
        let project = Project::load(&testdata("two_majors"), version("30.0.1")).expect("load");
        let findings = run(&project);
        assert_eq!(findings.len(), 1);
        let finding = &findings[0];
        assert_eq!(finding.rule_id, "BELL005");
        assert_eq!(finding.severity, Severity::Error);
        assert_eq!(finding.confidence, Confidence::High);
        assert!(finding.message.contains("more than one major line"));
        assert!(finding.message.contains("22.0.1"));
        assert!(finding.message.contains("30.0.0"));
        let location = finding.location.as_ref().expect("location");
        assert_eq!(location.file, PathBuf::from("Cargo.lock"));
    }

    #[test]
    fn flags_stellar_cli_older_than_sdk_30_needs() {
        let project = Project::load(&testdata("one_major"), version("29.0.0")).expect("load");
        let findings = run(&project);
        assert_eq!(findings.len(), 1);
        let finding = &findings[0];
        assert!(finding.message.contains("stellar-cli 29.0.0 is too old"));
        assert!(finding
            .message
            .contains("error: soroban-sdk requires stellar-cli v30.0.0+ to build a contract"));
        assert!(finding.fix_hint.contains("30.0.1"));
    }

    #[test]
    fn accepts_cli_at_or_above_the_minimum() {
        for cli in ["30.0.0", "30.0.1", "31.2.0"] {
            let project = Project::load(&testdata("one_major"), version(cli)).expect("load");
            assert!(run(&project).is_empty(), "stellar-cli {cli} should pass");
        }
    }

    #[test]
    fn skips_cli_check_when_cli_version_is_unknown() {
        let project = Project::load(&testdata("one_major"), None).expect("load");
        assert!(run(&project).is_empty());
    }

    #[test]
    fn flags_sdk_28_with_cli_older_than_25_2_0() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_lock(dir.path(), &[("soroban-sdk", "28.0.0")]);
        let project = Project::load(dir.path(), version("25.1.0")).expect("load");
        let findings = run(&project);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("25.2.0"));
    }

    #[test]
    fn accepts_sdk_28_with_cli_25_2_0() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_lock(dir.path(), &[("soroban-sdk", "28.0.0")]);
        let project = Project::load(dir.path(), version("25.2.0")).expect("load");
        assert!(run(&project).is_empty());
    }

    #[test]
    fn ignores_lockfiles_without_soroban_sdk() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_lock(dir.path(), &[("serde", "1.0.230")]);
        let project = Project::load(dir.path(), version("1.0.0")).expect("load");
        assert!(run(&project).is_empty());
    }

    #[test]
    fn ignores_projects_without_a_lockfile() {
        let dir = tempfile::tempdir().expect("temp dir");
        let project = Project::load(dir.path(), version("29.0.0")).expect("load");
        assert!(project.locks.is_empty());
        assert!(run(&project).is_empty());
    }

    fn write_lock_at(path: &Path, packages: &[(&str, &str)]) {
        let dir = path.parent().expect("parent");
        fs::create_dir_all(dir).expect("create dir");
        write_lock(dir, packages);
    }

    #[test]
    fn falls_back_to_one_lockfile_per_crate() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_lock_at(
            &dir.path().join("crate_a/Cargo.lock"),
            &[("soroban-sdk", "30.0.0")],
        );
        write_lock_at(
            &dir.path().join("crate_b/Cargo.lock"),
            &[("soroban-sdk", "30.0.0"), ("soroban-sdk", "22.0.1")],
        );
        write_lock_at(
            &dir.path().join("crate_c/Cargo.lock"),
            &[("serde", "1.0.230")],
        );
        write_lock_at(
            &dir.path().join("target/debug/Cargo.lock"),
            &[("soroban-sdk", "30.0.0"), ("soroban-sdk", "22.0.1")],
        );
        write_lock_at(
            &dir.path().join(".hidden/Cargo.lock"),
            &[("soroban-sdk", "30.0.0"), ("soroban-sdk", "22.0.1")],
        );
        let project = Project::load(dir.path(), version("30.0.1")).expect("load");
        assert!(project.per_crate_locks);
        let findings = run(&project);
        assert_eq!(findings.len(), 1);
        let finding = &findings[0];
        assert!(finding.message.contains("more than one major line"));
        let location = finding.location.as_ref().expect("location");
        assert_eq!(location.file, PathBuf::from("crate_b/Cargo.lock"));
    }

    #[test]
    fn flags_old_cli_per_crate_with_fallback() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_lock_at(
            &dir.path().join("crate_a/Cargo.lock"),
            &[("soroban-sdk", "30.0.0")],
        );
        write_lock_at(
            &dir.path().join("crate_b/Cargo.lock"),
            &[("soroban-sdk", "28.0.0")],
        );
        let project = Project::load(dir.path(), version("24.0.0")).expect("load");
        let findings = run(&project);
        assert_eq!(findings.len(), 2);
        let locations: Vec<String> = findings
            .iter()
            .map(|f| {
                f.location
                    .as_ref()
                    .expect("location")
                    .file
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        assert_eq!(locations, vec!["crate_a/Cargo.lock", "crate_b/Cargo.lock"]);
        assert!(findings[0].message.contains("30.0.0"));
        assert!(findings[1].message.contains("25.2.0"));
    }

    #[test]
    fn prefers_the_nearest_lockfile_over_crate_lockfiles() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_lock(dir.path(), &[("soroban-sdk", "30.0.0")]);
        write_lock_at(
            &dir.path().join("crate_a/Cargo.lock"),
            &[("soroban-sdk", "30.0.0"), ("soroban-sdk", "22.0.1")],
        );
        let project = Project::load(dir.path(), version("30.0.1")).expect("load");
        assert!(!project.per_crate_locks);
        assert_eq!(project.locks.len(), 1);
        assert!(run(&project).is_empty());
    }

    #[test]
    fn does_not_fall_back_when_the_target_is_a_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("lib.rs");
        fs::write(&source, "fn main() {}\n").expect("write source");
        write_lock_at(
            &dir.path().join("crate_a/Cargo.lock"),
            &[("soroban-sdk", "30.0.0"), ("soroban-sdk", "22.0.1")],
        );
        let project = Project::load(&source, version("29.0.0")).expect("load");
        assert!(project.locks.is_empty());
        assert!(run(&project).is_empty());
    }
}
