//! Deterministic fuzz-style checks for malformed and truncated Rust input.
//!
//! These tests do not call a fuzzer binary. They mutate fixed seeds in a
//! deterministic way and assert that loading, scanning and fix planning never
//! panic, and that files that fail to parse are skipped with a note.

use std::fs;
use std::path::Path;

use bellcheck_core::{apply_fixes, scan, FixOptions, Project, ScanOptions};

fn options() -> ScanOptions {
    ScanOptions {
        tool_version: "0.0.0-test".to_string(),
        started_at: "2026-12-30T00:00:00Z".to_string(),
    }
}

const SEEDS: &[&str] = &[
    r#"
use soroban_sdk::{contractimpl, Env, MuxedAddress};

macro_rules! key {
    ($addr:expr) => { (symbol_short!("dep"), $addr) };
}

struct Key {
    owner: MuxedAddress,
}

fn key_for(to: &MuxedAddress) -> Key {
    Key { owner: to.clone() }
}

#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        let key = key!(to);
        env.storage().persistent().set(&key, &amount);
        let _ = key_for(&to);
        let _ = to.id();
    }
}
"#,
    "fn a(to: MuxedAddress) { let (x, y) = (to, 1); env.storage().instance().set(&x, &y); }",
    "macro_rules! m { ($x:expr) => { m!($x) }; } fn f(env: Env, to: MuxedAddress) { let _ = m!(to); }",
    "#[contractimpl] impl V { pub fn transfer(e: Env, to: Address) {} }",
    "pub fn f(env: Env, to: MuxedAddress) -> Key { Key { owner: (to.clone(), to.id()) } }",
];

fn mutate(seed: &str, case: usize) -> String {
    let chars: Vec<char> = seed.chars().collect();
    match case % 5 {
        0 => {
            // Truncate at a character boundary.
            let keep = if chars.is_empty() {
                0
            } else {
                (case * 31) % chars.len()
            };
            chars[..keep].iter().collect()
        }
        1 => {
            // Drop braces and parentheses.
            seed.chars()
                .filter(|ch| !matches!(ch, '{' | '}' | '(' | ')'))
                .collect()
        }
        2 => {
            // Duplicate and reverse a piece.
            let mid = chars.len() / 2;
            let mut out: String = chars[..mid].iter().collect();
            let tail: String = chars[mid..].iter().rev().collect();
            out.push_str(&tail);
            out
        }
        3 => {
            // Inject a broken token sequence.
            let at = if chars.is_empty() {
                0
            } else {
                (case * 17) % chars.len()
            };
            let mut out: String = chars[..at].iter().collect();
            out.push_str("</#");
            out.extend(chars[at..].iter());
            out
        }
        _ => {
            // Replace one character with a quote.
            let mut out = chars.clone();
            if !out.is_empty() {
                let at = (case * 13) % out.len();
                out[at] = '"';
            }
            out.into_iter().collect()
        }
    }
}

fn scan_dir(root: &Path) -> bellcheck_core::ScanReport {
    let project = Project::load(root, None).expect("load");
    scan(&project, &options())
}

#[test]
fn malformed_and_truncated_files_never_panic() {
    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("src");
    fs::create_dir_all(&src).expect("src");

    for (seed_index, seed) in SEEDS.iter().enumerate() {
        for case in 0..120 {
            let path = src.join(format!("case_{seed_index}_{case}.rs"));
            fs::write(&path, mutate(seed, case + seed_index)).expect("write");
        }
    }
    // A few non-UTF-8 and empty files.
    fs::write(src.join("not_utf8.rs"), [0xff, 0xfe, 0x00, 0x80]).expect("write");
    fs::write(src.join("empty.rs"), "").expect("write");

    let report = scan_dir(dir.path());
    assert!(report
        .notes
        .iter()
        .any(|note| note.contains("source file(s) were skipped")));

    let project = Project::load(dir.path(), None).expect("load");
    let _ = apply_fixes(
        &project,
        &FixOptions {
            review: true,
            dry_run: true,
        },
    )
    .expect("fix plan");
}

#[test]
fn deeply_nested_and_recursive_inputs_never_panic() {
    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("src");
    fs::create_dir_all(&src).expect("src");

    let mut deep = String::from("pub fn f(env: Env, to: MuxedAddress) { let key = ");
    for _ in 0..80 {
        deep.push('(');
    }
    deep.push_str("to");
    for _ in 0..80 {
        deep.push(')');
    }
    deep.push_str("; env.storage().persistent().set(&key, &1); }\n");
    fs::write(src.join("deep.rs"), deep).expect("write");

    let recursive = r#"
macro_rules! loop_macro {
    ($x:expr) => { loop_macro!($x) };
}
pub fn f(env: Env, to: MuxedAddress) {
    let key = loop_macro!(to);
    env.storage().persistent().set(&key, &1);
}
"#;
    fs::write(src.join("recursive.rs"), recursive).expect("write");

    let self_recursive = r#"
fn key_for(to: MuxedAddress) -> Key {
    key_for(to)
}
pub fn f(env: Env, to: MuxedAddress) {
    let key = key_for(to);
    env.storage().persistent().set(&key, &1);
}
"#;
    fs::write(src.join("self_recursive.rs"), self_recursive).expect("write");

    let report = scan_dir(dir.path());
    assert!(report.summary.files_scanned >= 1);
}
