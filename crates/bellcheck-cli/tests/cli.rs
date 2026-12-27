//! CLI tests for the scan command and its exit codes.

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

#[test]
fn help_lists_the_scan_command() {
    cargo_bin_cmd!("bellcheck")
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("scan"));
}

#[test]
fn missing_path_is_a_usage_error() {
    cargo_bin_cmd!("bellcheck")
        .args(["scan", "/definitely/not/here"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("path not found"));
}

#[test]
fn clean_rust_file_exits_zero_and_reports_no_findings() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("lib.rs"), "pub fn hello() -> u32 { 42 }\n").expect("write");
    cargo_bin_cmd!("bellcheck")
        .args(["scan", dir.path().to_str().expect("utf-8 path")])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("No findings."));
}

#[test]
fn json_format_contains_the_schema_version() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("lib.rs"), "pub fn hello() {}\n").expect("write");
    cargo_bin_cmd!("bellcheck")
        .args([
            "scan",
            dir.path().to_str().expect("utf-8 path"),
            "--format",
            "json",
        ])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("\"schema_version\": 1"));
}

#[test]
fn invalid_stellar_cli_version_is_a_usage_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    cargo_bin_cmd!("bellcheck")
        .args([
            "scan",
            dir.path().to_str().expect("utf-8 path"),
            "--stellar-cli",
            "not-a-version",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("invalid --stellar-cli version"));
}

#[test]
fn invalid_chain_contract_id_is_a_usage_error() {
    cargo_bin_cmd!("bellcheck")
        .args(["chain", "not-a-contract"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("invalid contract ID"));
}

#[test]
fn chain_without_contract_or_wasm_is_a_usage_error() {
    cargo_bin_cmd!("bellcheck")
        .arg("chain")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("give a contract ID"));
}

#[test]
fn chain_with_missing_wasm_file_is_a_usage_error() {
    cargo_bin_cmd!("bellcheck")
        .args(["chain", "--wasm", "/definitely/not/here.wasm"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("could not read"));
}
