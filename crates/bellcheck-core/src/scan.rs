//! The scan engine: run registered rules over a loaded project and build a report.

use std::collections::BTreeMap;

use crate::config::apply_suppressions;
use crate::model::{
    Finding, ScanReport, Severity, SeverityCounts, Summary, Target, ToolInfo, KNOWN_LIMITS,
    SCHEMA_VERSION,
};
use crate::project::Project;
use crate::rules;

/// Inputs to a scan that come from outside the rules. Tests pass fixed values.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Tool version, taken from the CLI crate.
    pub tool_version: String,
    /// RFC 3339 timestamp supplied by the caller so results stay deterministic.
    pub started_at: String,
}

/// Run every registered rule on `project` and build a sorted, deterministic report.
pub fn scan(project: &Project, options: &ScanOptions) -> ScanReport {
    let mut findings = Vec::new();
    let analysis = crate::flow::ProjectAnalysis::build(project);
    for rule in rules::file_rules() {
        for file in &project.files {
            rule.check_file(file, &analysis, &mut findings);
        }
    }
    for rule in rules::project_rules() {
        rule.check_project(project, &mut findings);
    }
    let suppression = apply_suppressions(project, &mut findings);
    sort_findings(&mut findings);
    let mut notes = build_notes(project);
    if let Some(note) = suppression.note() {
        notes.push(note);
    }
    build_report(
        findings,
        Target {
            kind: "path".to_string(),
            value: project.root.display().to_string(),
        },
        options.tool_version.clone(),
        options.started_at.clone(),
        notes,
        project.files.len(),
    )
}

/// Build a report from findings and notes. Used by the path scan and by chain mode.
pub fn build_report(
    mut findings: Vec<Finding>,
    target: Target,
    tool_version: String,
    started_at: String,
    notes: Vec<String>,
    files_scanned: usize,
) -> ScanReport {
    sort_findings(&mut findings);
    let summary = summarize(&findings, files_scanned);
    ScanReport {
        schema_version: SCHEMA_VERSION,
        tool: ToolInfo {
            name: "bellcheck".to_string(),
            version: tool_version,
        },
        target,
        started_at,
        findings,
        summary,
        notes,
        limits: KNOWN_LIMITS
            .iter()
            .map(|limit| (*limit).to_string())
            .collect(),
    }
}

/// Sort findings in place by file, line, column and rule id.
pub fn sort_findings(findings: &mut [Finding]) {
    findings.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
}

fn sort_key(finding: &Finding) -> (String, u32, u32, &str) {
    match &finding.location {
        Some(location) => (
            location.file.to_string_lossy().replace('\\', "/"),
            location.line,
            location.column,
            finding.rule_id.as_str(),
        ),
        None => (String::new(), 0, 0, finding.rule_id.as_str()),
    }
}

fn summarize(findings: &[Finding], files_scanned: usize) -> Summary {
    let mut by_severity = SeverityCounts::default();
    let mut by_rule: BTreeMap<String, usize> = BTreeMap::new();
    for finding in findings {
        match finding.severity {
            Severity::Error => by_severity.error += 1,
            Severity::Warn => by_severity.warn += 1,
            Severity::Info => by_severity.info += 1,
        }
        *by_rule.entry(finding.rule_id.clone()).or_insert(0) += 1;
    }
    Summary {
        files_scanned,
        findings_total: findings.len(),
        findings_by_severity: by_severity,
        findings_by_rule: by_rule,
    }
}

/// Notes about checks that were skipped or inputs that were not usable.
fn build_notes(project: &Project) -> Vec<String> {
    let mut notes = Vec::new();
    if !project.skipped_files.is_empty() {
        notes.push(format!(
            "{} source file(s) were skipped: {}",
            project.skipped_files.len(),
            project.skipped_files.join(", ")
        ));
    }
    let has_sdk_versions = project
        .locks
        .iter()
        .any(|lock| !lock.soroban_sdk_versions.is_empty());
    if project.locks.is_empty() {
        notes.push(
            "BELL005: no Cargo.lock found at or above the scanned path; soroban-sdk version checks were skipped."
                .to_string(),
        );
    } else {
        if project.per_crate_locks {
            notes.push(format!(
                "BELL005: no root Cargo.lock found; checked {} crate Cargo.lock file(s) under the scanned path.",
                project.locks.len()
            ));
        }
        if has_sdk_versions && project.stellar_cli_version.is_none() {
            notes.push(
                "BELL005: stellar-cli version not checked (not found on PATH and --stellar-cli not given)."
                    .to_string(),
            );
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Location;
    use std::path::PathBuf;

    fn testdata(name: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("testdata")
            .join("bell005")
            .join(name)
    }

    fn options() -> ScanOptions {
        ScanOptions {
            tool_version: "0.1.0".to_string(),
            started_at: "2026-12-26T20:00:00Z".to_string(),
        }
    }

    #[test]
    fn adds_a_note_when_stellar_cli_is_not_checked() {
        let project = Project::load(&testdata("one_major"), None).expect("load");
        let report = scan(&project, &options());
        assert!(report
            .notes
            .iter()
            .any(|note| note.contains("stellar-cli version not checked")));
        assert!(report.findings.is_empty());
    }

    #[test]
    fn adds_a_note_when_there_is_no_lockfile() {
        let dir = tempfile::tempdir().expect("temp dir");
        let project = Project::load(dir.path(), None).expect("load");
        let report = scan(&project, &options());
        assert!(report
            .notes
            .iter()
            .any(|note| note.contains("no Cargo.lock found")));
    }

    #[test]
    fn adds_a_note_when_per_crate_lockfiles_are_used() {
        let dir = tempfile::tempdir().expect("temp dir");
        for crate_name in ["crate_a", "crate_b"] {
            let crate_dir = dir.path().join(crate_name);
            std::fs::create_dir_all(&crate_dir).expect("create dir");
            std::fs::write(
                crate_dir.join("Cargo.lock"),
                "version = 4\n\n[[package]]\nname = \"soroban-sdk\"\nversion = \"30.0.0\"\n",
            )
            .expect("write lockfile");
        }
        let project = Project::load(dir.path(), None).expect("load");
        let report = scan(&project, &options());
        assert!(report
            .notes
            .iter()
            .any(|note| note.contains("no root Cargo.lock found; checked 2 crate Cargo.lock")));
        assert!(report
            .notes
            .iter()
            .any(|note| note.contains("stellar-cli version not checked")));
        assert!(report.findings.is_empty());
    }

    #[test]
    fn sorts_findings_by_file_line_column_and_rule() {
        let meta = crate::rules::bell001_muxed_storage_key::META;
        let at = |file: &str, line: u32, column: u32, rule: &str| {
            let mut finding = Finding::from_meta(
                &meta,
                Some(Location {
                    file: PathBuf::from(file),
                    line,
                    column,
                    end_line: line,
                    end_column: column + 1,
                }),
                "message",
            );
            finding.rule_id = rule.to_string();
            finding
        };
        let mut findings = vec![
            at("b.rs", 1, 1, "BELL001"),
            at("a.rs", 9, 1, "BELL001"),
            at("a.rs", 2, 5, "BELL002"),
            at("a.rs", 2, 5, "BELL001"),
        ];
        sort_findings(&mut findings);
        let order: Vec<(String, u32, String)> = findings
            .iter()
            .map(|f| {
                let location = f.location.as_ref().expect("location");
                (
                    location.file.to_string_lossy().to_string(),
                    location.line,
                    f.rule_id.clone(),
                )
            })
            .collect();
        assert_eq!(
            order,
            vec![
                ("a.rs".to_string(), 2, "BELL001".to_string()),
                ("a.rs".to_string(), 2, "BELL002".to_string()),
                ("a.rs".to_string(), 9, "BELL001".to_string()),
                ("b.rs".to_string(), 1, "BELL001".to_string()),
            ]
        );
    }

    #[test]
    fn bellcheck_toml_suppresses_a_file_and_records_a_note() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).expect("create src");
        std::fs::write(
            src.join("lib.rs"),
            "#[contractimpl]\nimpl Vault {\n    pub fn deposit(env: Env, to: Address, amount: i128) {}\n    pub fn credit(env: Env, account: Address, amount: i128) {}\n}\n",
        )
        .expect("write source");
        std::fs::write(
            dir.path().join("bellcheck.toml"),
            "[suppress]\nBELL002 = [\"src\"]\n",
        )
        .expect("write config");
        let project = Project::load(dir.path(), None).expect("load");
        let report = scan(&project, &options());
        assert!(report.findings.is_empty());
        assert!(report
            .notes
            .iter()
            .any(|note| note.contains("Suppressed 2 finding(s)") && note.contains("BELL002=2")));
    }

    #[test]
    fn bellcheck_toml_suppresses_only_the_listed_line() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).expect("create src");
        std::fs::write(
            src.join("lib.rs"),
            "#[contractimpl]\nimpl Vault {\n    pub fn deposit(env: Env, to: Address, amount: i128) {}\n    pub fn credit(env: Env, account: Address, amount: i128) {}\n}\n",
        )
        .expect("write source");
        std::fs::write(
            dir.path().join("bellcheck.toml"),
            "[suppress]\nBELL002 = [\"src/lib.rs:3\"]\n",
        )
        .expect("write config");
        let project = Project::load(dir.path(), None).expect("load");
        let report = scan(&project, &options());
        assert_eq!(report.findings.len(), 1);
        assert!(report.findings[0].message.contains("`credit`"));
        assert!(report
            .notes
            .iter()
            .any(|note| note.contains("Suppressed 1 finding(s)")));
    }

    #[test]
    fn wildcard_suppresses_project_findings_too() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join("src")).expect("create src");
        std::fs::write(dir.path().join("src/lib.rs"), "pub fn hello() {}\n").expect("write");
        std::fs::write(
            dir.path().join("bellcheck.toml"),
            "[suppress]\nBELL005 = [\"*\"]\n",
        )
        .expect("write config");
        let project = Project::load(dir.path(), None).expect("load");
        let report = scan(&project, &options());
        assert!(report.findings.is_empty());
    }

    #[test]
    fn inline_allow_comments_suppress_one_line_or_the_whole_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).expect("create src");
        std::fs::write(
            src.join("lib.rs"),
            "#[contractimpl]\nimpl Vault {\n    // bellcheck: allow(BELL002)\n    pub fn deposit(env: Env, to: Address, amount: i128) {}\n    pub fn credit(env: Env, account: Address, amount: i128) {}\n}\n",
        )
        .expect("write source");
        let project = Project::load(dir.path(), None).expect("load");
        let report = scan(&project, &options());
        assert_eq!(report.findings.len(), 1);
        assert!(report.findings[0].message.contains("`credit`"));
        assert!(report
            .notes
            .iter()
            .any(|note| note.contains("Suppressed 1 finding(s)")));

        std::fs::write(
            src.join("lib.rs"),
            "// bellcheck: allow-file(BELL002)\n#[contractimpl]\nimpl Vault {\n    pub fn deposit(env: Env, to: Address, amount: i128) {}\n    pub fn credit(env: Env, account: Address, amount: i128) {}\n}\n",
        )
        .expect("write source");
        let project = Project::load(dir.path(), None).expect("load");
        let report = scan(&project, &options());
        assert!(report.findings.is_empty());
        assert!(report
            .notes
            .iter()
            .any(|note| note.contains("Suppressed 2 finding(s)")));
    }

    #[test]
    fn suppression_fixture_keeps_unlisted_warnings_and_drops_listed_ones() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("testdata")
            .join("suppression");
        let project = Project::load(&root, None).expect("load");
        let report = scan(&project, &options());
        assert_eq!(report.findings.len(), 1);
        assert!(report.findings[0].message.contains("`deposit`"));
        assert_eq!(
            report.findings[0]
                .location
                .as_ref()
                .expect("location")
                .file
                .to_string_lossy(),
            "src/lib.rs"
        );
        assert!(report
            .notes
            .iter()
            .any(|note| note.contains("Suppressed 1 finding(s)") && note.contains("BELL002=1")));
    }

    #[test]
    fn a_bad_bellcheck_toml_is_a_load_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(
            dir.path().join("bellcheck.toml"),
            "[suppress]\nBELL999 = []\n",
        )
        .expect("write config");
        let err = Project::load(dir.path(), None).unwrap_err();
        assert!(err.to_string().contains("invalid bellcheck.toml"));
        assert!(err.to_string().contains("unknown rule"));
    }

    #[test]
    fn summary_counts_findings_by_severity_and_rule() {
        let project = Project::load(
            &testdata("two_majors"),
            Some(semver::Version::new(30, 0, 1)),
        )
        .expect("load");
        let report = scan(&project, &options());
        assert_eq!(report.summary.findings_total, 1);
        assert_eq!(report.summary.findings_by_severity.error, 1);
        assert_eq!(report.summary.findings_by_rule.get("BELL005"), Some(&1));
        assert!(!report.limits.is_empty());
        assert_eq!(report.schema_version, SCHEMA_VERSION);
    }
}
