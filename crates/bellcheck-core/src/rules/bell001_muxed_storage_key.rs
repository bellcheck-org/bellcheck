//! BELL001 muxed-storage-key.
//!
//! Flags a `MuxedAddress` value used as a storage key. Under Protocol 30
//! (CAP-84) a muxed contract address cannot be a storage key and the host traps.
//! The fix is to key by `to.address()` and publish `to.id()` in events.
//!
//! Detection uses the value-flow engine in `flow.rs`. It follows locals,
//! tuples, struct fields, helper returns and simple local `macro_rules!`
//! macros across the scanned project. See `docs/RULES.md` and `docs/LIMITS.md`.

use crate::flow::{self, ProjectAnalysis};
use crate::model::{Confidence, Finding, Location, RuleMeta, Severity};
use crate::project::SourceFile;
use crate::rules::Rule;

/// Metadata for BELL001.
pub const META: RuleMeta = RuleMeta {
    id: "BELL001",
    slug: "muxed-storage-key",
    title: "MuxedAddress used as a storage key",
    severity: Severity::Error,
    confidence: Confidence::High,
    caps: &["CAP-84"],
    source_urls: &[
        "https://stellar.org/blog/developers/bell-protocol-30-upgrade-guide",
        "https://github.com/stellar/stellar-protocol/blob/master/core/cap-0084.md",
        "https://github.com/stellar/rs-soroban-sdk/releases/tag/v30.0.0",
    ],
    rationale: "Under Protocol 30 (CAP-84) a muxed contract address cannot be used as a contract storage key. The host traps when it finds one in a storage key.",
    fix_hint: "Key storage by to.address() (the G... or C... address) and publish to.id() in events.",
};

/// BELL001: flags a `MuxedAddress` value used as a storage key.
pub struct Bell001MuxedStorageKey;

impl Rule for Bell001MuxedStorageKey {
    fn meta(&self) -> RuleMeta {
        META
    }

    fn check_file(&self, file: &SourceFile, analysis: &ProjectAnalysis, out: &mut Vec<Finding>) {
        for hit in flow::bell001_hits(file, analysis) {
            let name = hit.name;
            let message = format!(
                "Storage key mentions `{name}`, which is a `MuxedAddress`. The host traps when a muxed contract address (`W...`) is in a storage key. Store under `{name}.address()` and publish `{name}.id()` in events."
            );
            out.push(Finding::from_meta(
                &META,
                Some(Location::from_span(file.relative_path.clone(), hit.span)),
                message,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::bell001_hits;
    use crate::syn_util::source_file_for_test;

    fn check(source: &str) -> Vec<Finding> {
        let file = source_file_for_test(source);
        let analysis = ProjectAnalysis::from_files(&[&file]);
        let mut out = Vec::new();
        Bell001MuxedStorageKey.check_file(&file, &analysis, &mut out);
        out
    }

    #[test]
    fn flags_muxed_address_used_directly_as_key() {
        let findings = check(
            r#"
use soroban_sdk::{contract, contractimpl, Env, MuxedAddress};

#[contract]
pub struct Vault;

#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        env.storage().persistent().set(&to, &amount);
    }
}
"#,
        );
        assert_eq!(findings.len(), 1);
        let finding = &findings[0];
        assert_eq!(finding.rule_id, "BELL001");
        assert_eq!(finding.severity, Severity::Error);
        assert_eq!(finding.confidence, Confidence::High);
        assert!(finding.message.contains("`to`"));
        assert!(finding.fix_hint.contains("to.address()"));
        let location = finding.location.as_ref().expect("location");
        assert_eq!(location.file.to_string_lossy(), "src/lib.rs");
        assert_eq!(location.line, 10);
    }

    #[test]
    fn flags_muxed_value_inside_a_tuple_key() {
        let findings = check(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key = (symbol_short!("dep"), to);
    env.storage().persistent().set(&key, &amount);
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`key`"));
    }

    #[test]
    fn flags_typed_local_and_struct_constructor_keys() {
        let findings = check(
            r#"
pub fn record(env: Env, owner: MuxedAddress) {
    let muxed: MuxedAddress = owner;
    env.storage().instance().get(&muxed);
    env.storage().persistent().has(&Key { owner: muxed.clone() });
}
"#,
        );
        assert_eq!(findings.len(), 2);
    }

    #[test]
    fn flags_alias_of_muxed_address() {
        let findings = check(
            r#"
use soroban_sdk::{Env, MuxedAddress as Muxed};

pub fn record(env: Env, to: Muxed) {
    env.storage().temporary().has(&to);
}
"#,
        );
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn does_not_flag_the_base_address() {
        let findings = check(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let base = to.address();
    env.storage().persistent().set(&base, &amount);
    env.storage().persistent().set(&to.address(), &amount);
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn does_not_flag_plain_address_keys() {
        let findings = check(
            r#"
pub fn deposit(env: Env, to: Address, amount: i128) {
    env.storage().persistent().set(&to, &amount);
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn does_not_flag_values_stored_under_a_separate_key() {
        let findings = check(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let base = to.address();
    let key = (symbol_short!("dep"), base.clone());
    env.storage().persistent().set(&key, &amount);
    Deposit { to: base, to_muxed_id: to.id(), amount }.publish(&env);
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn follows_helper_functions_when_defined() {
        let findings = check(
            r#"
struct Key {
    owner: MuxedAddress,
    tag: u32,
}

fn key_for(to: &MuxedAddress) -> Key {
    Key { owner: to.clone(), tag: 1 }
}

pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key = key_for(&to);
    env.storage().persistent().set(&key, &amount);
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`key`"));
    }

    #[test]
    fn does_not_guess_an_undefined_helper() {
        let findings = check(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key = key_for(&to);
    env.storage().persistent().set(&key, &amount);
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn flags_through_local_macro_expansion() {
        let findings = check(
            r#"
macro_rules! key {
    ($addr:expr) => { (symbol_short!("dep"), $addr) };
}

pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key = key!(to);
    env.storage().persistent().set(&key, &amount);
}
"#,
        );
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn local_handles_cover_all_storage_tiers() {
        for tier in ["persistent", "instance", "temporary"] {
            let hits = check(&format!(
                "fn f(env: Env,to: MuxedAddress) {{\n                let store = env.storage().{tier}();\n                store.set(&to, &1);\n                store.get(&(0,to));\n            }}"
            ));
            assert_eq!(hits.len(), 2);
            assert_eq!(hits[0].location.as_ref().unwrap().line, 3);
        }
    }

    #[test]
    fn local_handles_restore_outer_bindings() {
        let hits = check(
            "fn f(env: Env,to: MuxedAddress) {
            let s = env.storage().persistent();
            { let s = other(); s.set(&to,&1); }
            { let to = to.address(); s.has(&to); }
            s.remove(&to);
        }",
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].location.as_ref().unwrap().line, 5);
    }

    #[test]
    fn local_handles_ignore_unrelated_receivers_and_safe_keys() {
        assert!(check(
            "fn f(env: Env,to: MuxedAddress) {
            let s = env.storage().instance();
            s.get(&to.address());
            s.set(&0, &to);
            other.set(&to, &1);
            { let inner = env.storage().temporary(); }
            inner.has(&to);
        }"
        )
        .is_empty());
    }

    #[test]
    fn local_handles_do_not_guess_mutable_receivers() {
        assert!(check(
            "fn f(env: Env,to: MuxedAddress) {
            let mut store = env.storage().temporary();
            store = other();
            store.set(&to,&1);
        }"
        )
        .is_empty());
    }

    #[test]
    fn fix_sites_mark_the_muxed_path() {
        let file = source_file_for_test(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    env.storage().persistent().set(&to, &amount);
}
"#,
        );
        let analysis = ProjectAnalysis::from_files(&[&file]);
        let hits = bell001_hits(&file, &analysis);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].fixes.len(), 1);
        assert_eq!(hits[0].fixes[0].replacement, "to.address()");
    }
}
