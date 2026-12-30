//! BELL003 muxed-id-assumes-account.
//!
//! Flags reads of `MuxedAddress::id()` on a value known to be a `MuxedAddress`.
//! Protocol 30 (CAP-84) allows a muxed address with an id to be a contract
//! (`W...`), not only an account (`M...`). A contract that reads `id()` must
//! not assume the base address is an account. The finding is a review prompt,
//! not a bug: the id is fine in events and in stored attribution data. Use
//! `address()` for the address that holds a balance or authorizes.
//!
//! Detection uses the value-flow engine in `flow.rs`, so it follows locals,
//! struct fields, helper returns and simple local macros. An `.id()` call used
//! directly as a struct field value (the event pattern, for example
//! `to_muxed_id: to.id()`) and an `.id()` inside `env.events().publish(...)`
//! are not flagged.

use crate::flow::{self, ProjectAnalysis};
use crate::model::{Confidence, Finding, Location, RuleMeta, Severity};
use crate::project::SourceFile;
use crate::rules::Rule;

/// Metadata for BELL003.
pub const META: RuleMeta = RuleMeta {
    id: "BELL003",
    slug: "muxed-id-assumes-account",
    title: "MuxedAddress id read where the base may be a contract",
    severity: Severity::Warn,
    confidence: Confidence::Low,
    caps: &["CAP-84"],
    source_urls: &[
        "https://stellar.org/blog/developers/soroban-rust-sdk-v30",
        "https://github.com/stellar/rs-soroban-sdk/releases/tag/v30.0.0",
    ],
    rationale: "In SDK 30 a muxed address with an id may be a muxed contract (W...), not only a muxed account (M...). Code that reads id() must not assume the base address is an account. Use address() for the address that holds a balance or authorizes, and keep id() for events and off-chain attribution.",
    fix_hint: "Review this use of id(). Use to.address() for the address that holds a balance or authorizes. Keep to.id() only in events or stored attribution data, never as an account identity.",
};

/// BELL003: flags reads of `MuxedAddress::id()` on a tracked muxed value.
pub struct Bell003MuxedIdAssumesAccount;

impl Rule for Bell003MuxedIdAssumesAccount {
    fn meta(&self) -> RuleMeta {
        META
    }

    fn check_file(&self, file: &SourceFile, analysis: &ProjectAnalysis, out: &mut Vec<Finding>) {
        for hit in flow::bell003_hits(file, analysis) {
            let name = hit.name;
            let message = format!(
                "Review prompt: `{name}.id()` is read. In Protocol 30 a muxed address with an id can be an account (`M...`) or a contract (`W...`), so do not assume the base is an account. Use `{name}.address()` for the address that holds a balance or authorizes; keep `{name}.id()` for events and attribution."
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
    use crate::syn_util::source_file_for_test;

    fn check(source: &str) -> Vec<Finding> {
        let file = source_file_for_test(source);
        let analysis = ProjectAnalysis::from_files(&[&file]);
        let mut out = Vec::new();
        Bell003MuxedIdAssumesAccount.check_file(&file, &analysis, &mut out);
        out
    }

    #[test]
    fn flags_id_read_on_a_muxed_address_parameter() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        let id = to.id();
        env.storage().persistent().set(&id, &amount);
    }
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "BELL003");
        assert!(findings[0].message.contains("Review prompt"));
        assert!(findings[0].message.contains("`to.id()`"));
    }

    #[test]
    fn flags_id_read_on_a_local_bound_from_a_muxed_parameter() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress) {
        let payer = to;
        let id = payer.clone().id();
    }
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`payer.id()`"));
    }

    #[test]
    fn flags_id_on_a_struct_field_and_a_helper_return() {
        let findings = check(
            r#"
struct Record {
    owner: MuxedAddress,
    tag: u32,
}

fn make_owner(to: MuxedAddress) -> MuxedAddress {
    to
}

pub fn deposit(env: Env, to: MuxedAddress) {
    let owner = make_owner(to.clone());
    let id = owner.id();
    let record = Record { owner: to, tag: 1 };
    let other = record.owner.id();
    let tag = record.tag;
}
"#,
        );
        assert_eq!(findings.len(), 2);
    }

    #[test]
    fn flags_id_inside_a_local_macro_expansion() {
        let findings = check(
            r#"
macro_rules! read_id {
    ($who:expr) => { $who.id() };
}

pub fn deposit(env: Env, to: MuxedAddress) {
    let id = read_id!(to);
}
"#,
        );
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn does_not_flag_address_only_code() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        let base = to.address();
        env.storage().persistent().set(&base, &amount);
    }
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn does_not_flag_id_in_an_event_struct_field() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        let base = to.address();
        Deposit { to: base, to_muxed_id: to.id(), amount }.publish(&env);
    }
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn skips_test_files() {
        let mut file = source_file_for_test(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress) {
        let id = to.id();
    }
}
"#,
        );
        file.relative_path = std::path::PathBuf::from("tests/deposit.rs");
        let analysis = ProjectAnalysis::from_files(&[&file]);
        let mut out = Vec::new();
        Bell003MuxedIdAssumesAccount.check_file(&file, &analysis, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn skips_cfg_test_functions_and_impls() {
        let findings = check(
            r#"
#[cfg(test)]
fn helper(to: MuxedAddress) {
    let id = to.id();
}

#[cfg(test)]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress) {
        let id = to.id();
    }
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn flags_id_nested_in_a_call_inside_a_struct_field() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        let event = Deposit { to_muxed_id: wrap(to.id()), amount };
    }
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`to.id()`"));
    }

    #[test]
    fn does_not_flag_id_in_event_publish_arguments() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        env.events().publish((symbol_short!("dep"), to.id()), amount);
    }
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn still_flags_id_in_a_non_event_publish_call() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        ledger.publish(to.id(), amount);
    }
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`to.id()`"));
    }

    #[test]
    fn does_not_flag_id_on_other_types() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: Address, request: Request) {
        let id = request.id();
        let other = to.id();
    }
}
"#,
        );
        assert!(findings.is_empty());
    }
}
