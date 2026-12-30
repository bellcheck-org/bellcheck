//! CLI tests for the scan command and its exit codes.

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use stellar_xdr::{
    Limits, ScSpecEntry, ScSpecFunctionInputV0, ScSpecFunctionV0, ScSpecTypeDef, StringM, VecM,
    WriteXdr,
};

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

#[test]
fn chain_rejects_contract_id_and_wasm_together() {
    cargo_bin_cmd!("bellcheck")
        .args(["chain", "not-a-contract", "--wasm", "vault.wasm"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("not both"));
}

fn wasm_with_spec() -> Vec<u8> {
    let input = |name: &str, type_: ScSpecTypeDef| ScSpecFunctionInputV0 {
        doc: StringM::default(),
        name: name.as_bytes().to_vec().try_into().expect("input name"),
        type_,
    };
    let function = |name: &str, inputs: Vec<ScSpecFunctionInputV0>| {
        ScSpecEntry::FunctionV0(ScSpecFunctionV0 {
            doc: StringM::default(),
            name: name.as_bytes().to_vec().try_into().expect("function name"),
            inputs: inputs.try_into().expect("inputs"),
            outputs: VecM::default(),
        })
    };
    let entries = [
        function(
            "deposit",
            vec![
                input("to", ScSpecTypeDef::Address),
                input("amount", ScSpecTypeDef::I128),
            ],
        ),
        function("amount", vec![input("to", ScSpecTypeDef::Address)]),
    ];
    let mut spec = Vec::new();
    for entry in entries {
        spec.extend(entry.to_xdr(Limits::none()).expect("encode spec"));
    }
    let name = b"contractspecv0";
    let mut section = vec![name.len() as u8];
    section.extend_from_slice(name);
    section.extend_from_slice(&spec);
    let mut len = Vec::new();
    let mut n = section.len() as u32;
    loop {
        let mut byte = (n & 0x7f) as u8;
        n >>= 7;
        if n != 0 {
            byte |= 0x80;
        }
        len.push(byte);
        if n == 0 {
            break;
        }
    }
    let mut wasm = b"\0asm\x01\0\0\0".to_vec();
    wasm.push(0);
    wasm.extend_from_slice(&len);
    wasm.extend_from_slice(&section);
    wasm
}

#[test]
fn chain_wasm_checks_offline_and_adds_source_lines() {
    let dir = tempfile::tempdir().expect("temp dir");
    let wasm_path = dir.path().join("vault.wasm");
    std::fs::write(&wasm_path, wasm_with_spec()).expect("write wasm");
    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir).expect("create src dir");
    std::fs::write(
        src_dir.join("lib.rs"),
        "use soroban_sdk::{contractimpl, Address, Env};\n#[contractimpl]\nimpl Vault {\n    pub fn deposit(env: Env, to: Address, amount: i128) {}\n}\n",
    )
    .expect("write source");
    cargo_bin_cmd!("bellcheck")
        .arg("chain")
        .arg("--wasm")
        .arg(&wasm_path)
        .arg("--source")
        .arg(dir.path())
        .args(["--rpc-url", "http://127.0.0.1:1", "--fail-on", "warn"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("BELL002C"))
        .stdout(predicate::str::contains("src/lib.rs"))
        .stdout(predicate::str::contains("line 4"))
        .stdout(predicate::str::contains("Executable: local Wasm file"));
}

#[test]
fn clean_html_report_writes_to_file_without_stdout() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn hello() {}").unwrap();
    cargo_bin_cmd!("bellcheck")
        .current_dir(dir.path())
        .args(["scan", ".", "--format", "html", "--output", "report.html"])
        .assert()
        .success()
        .stdout("");
    let page = std::fs::read_to_string(dir.path().join("report.html")).unwrap();
    assert!(page.starts_with("<!doctype html>"));
    assert!(page.contains("No findings."));
}

#[test]
fn bellcheck_toml_suppresses_a_warning_and_exits_zero() {
    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).expect("create src");
    std::fs::write(
        src.join("lib.rs"),
        "#[contractimpl]\nimpl Vault {\n    pub fn deposit(env: Env, to: Address, amount: i128) {}\n}\n",
    )
    .expect("write source");
    std::fs::write(
        dir.path().join("bellcheck.toml"),
        "[suppress]\nBELL002 = [\"src/lib.rs\"]\n",
    )
    .expect("write config");
    cargo_bin_cmd!("bellcheck")
        .args([
            "scan",
            dir.path().to_str().expect("utf-8 path"),
            "--fail-on",
            "warn",
        ])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("No findings."))
        .stdout(predicate::str::contains("Suppressed 1 finding(s)"))
        .stdout(predicate::str::contains("BELL002=1"));
}

#[test]
fn a_bad_bellcheck_toml_exits_with_an_internal_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("bellcheck.toml"),
        "[suppress]\nBELL999 = []\n",
    )
    .expect("write config");
    cargo_bin_cmd!("bellcheck")
        .args(["scan", dir.path().to_str().expect("utf-8 path")])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("invalid bellcheck.toml"));
}

#[test]
fn chain_html_preserves_warning_exit_code_without_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.wasm");
    std::fs::write(&path, wasm_with_spec()).unwrap();
    cargo_bin_cmd!("bellcheck")
        .args(["chain", "--wasm"])
        .arg(path)
        .args(["--format", "html", "--fail-on", "warn"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("<!doctype html>"))
        .stdout(predicate::str::contains("BELL002C"))
        .stdout(predicate::str::contains("Executable: local Wasm file"));
}

#[test]
fn explicit_scan_config_and_command_line_precedence() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("lib.rs"),
        "#[contractimpl] impl Vault { pub fn deposit(to: Address) {} }",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("settings.toml"),
        "format='json'\nfail-on='warn'\nstellar-cli='30.0.1'",
    )
    .unwrap();
    let run = || {
        let mut cmd = cargo_bin_cmd!("bellcheck");
        cmd.current_dir(dir.path()).args(["scan", "."]);
        cmd
    };
    run()
        .assert()
        .success()
        .stdout(predicate::str::contains("Summary:"));
    run()
        .args(["--config", "settings.toml"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("\"schema_version\""));
    run()
        .args([
            "--config",
            "settings.toml",
            "--fail-on",
            "never",
            "--format",
            "text",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Summary:"));
}

#[test]
fn fix_applies_a_bell001_fix_and_rescans_clean() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("lib.rs");
    std::fs::write(
        &path,
        "pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {\n    env.storage().persistent().set(&to, &amount);\n}\n",
    )
    .expect("write");
    cargo_bin_cmd!("bellcheck")
        .args(["scan", dir.path().to_str().expect("utf-8 path"), "--fix"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("No findings."))
        .stdout(predicate::str::contains(
            "Fix: Applied 1 fix(es) in 1 file(s).",
        ))
        .stderr(predicate::str::contains("fixed lib.rs:2 [BELL001]"));
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(text.contains("set(&to.address(), &amount)"));
}

#[test]
fn fix_leaves_review_prompts_alone_unless_opted_in() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("lib.rs");
    let source = "#[contractimpl]\nimpl Vault {\n    pub fn deposit(env: Env, to: Address, amount: i128) {\n        env.storage().persistent().set(&to, &amount);\n    }\n}\n";
    std::fs::write(&path, source).expect("write");
    cargo_bin_cmd!("bellcheck")
        .args(["scan", dir.path().to_str().expect("utf-8 path"), "--fix"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("BELL002"));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), source);

    cargo_bin_cmd!("bellcheck")
        .args([
            "scan",
            dir.path().to_str().expect("utf-8 path"),
            "--fix-review",
            "--fail-on",
            "warn",
        ])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("No findings."))
        .stderr(predicate::str::contains("[BELL002]"));
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(text.contains("to: soroban_sdk::MuxedAddress"));
    assert!(text.contains("let to = to.address();"));
}

#[test]
fn dry_run_shows_fixes_without_writing_and_needs_a_fix_flag() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("lib.rs");
    let source = "pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {\n    env.storage().persistent().set(&to, &amount);\n}\n";
    std::fs::write(&path, source).expect("write");
    cargo_bin_cmd!("bellcheck")
        .args([
            "scan",
            dir.path().to_str().expect("utf-8 path"),
            "--dry-run",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--dry-run needs --fix"));
    cargo_bin_cmd!("bellcheck")
        .args([
            "scan",
            dir.path().to_str().expect("utf-8 path"),
            "--fix",
            "--dry-run",
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains(
            "Would apply 1 fix(es) in 1 file(s).",
        ))
        .stderr(predicate::str::contains("would fix lib.rs:2 [BELL001]"));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), source);
}

#[test]
fn invalid_config_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    for config in ["fail_on='never'", "format='pdf'", "fail-on=["] {
        std::fs::write(dir.path().join("bad.toml"), config).unwrap();
        cargo_bin_cmd!("bellcheck")
            .current_dir(dir.path())
            .args(["scan", ".", "--config", "bad.toml"])
            .assert()
            .code(2)
            .stderr(predicate::str::contains("bad.toml"));
    }
}
