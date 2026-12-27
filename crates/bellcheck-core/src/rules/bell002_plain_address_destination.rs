//! BELL002 plain-address-destination.
//!
//! Flags a transfer-like contract function whose destination parameter is a
//! plain `Address`. Under Protocol 30 the host rejects `W` (muxed contract) and
//! `M` (muxed account) addresses for such a parameter. A function declared with
//! `MuxedAddress` accepts both.
//!
//! This is a compatibility warning, not a bug. A contract that never wants muxed
//! addresses needs no change.

use crate::model::{Confidence, Finding, Location, RuleMeta, Severity};
use crate::project::SourceFile;
use crate::rules::Rule;
use crate::syn_util::{
    attr_is_cfg_test, contract_functions, contract_impls, is_test_file, type_aliases,
    type_last_segment, typed_params,
};

/// Metadata for BELL002.
pub const META: RuleMeta = RuleMeta {
    id: "BELL002",
    slug: "plain-address-destination",
    title: "Destination taken as a plain Address rejects muxed addresses",
    severity: Severity::Warn,
    confidence: Confidence::Medium,
    caps: &["CAP-84"],
    source_urls: &[
        "https://stellar.org/blog/developers/bell-protocol-30-upgrade-guide",
        "https://stellar.org/blog/developers/soroban-rust-sdk-v30",
    ],
    rationale: "Under Protocol 30 a function declared with a plain Address rejects W (muxed contract) and M (muxed account) addresses. A function declared with MuxedAddress accepts both. This is a compatibility warning, not a bug.",
    fix_hint: "If customers should be able to use muxed addresses, take MuxedAddress instead, use to.address() for the address that holds the balance or authorizes, and publish to.id() in events. If the contract never wants muxed addresses, no change is needed.",
};

/// Function names that move value to a destination.
pub const TRANSFER_LIKE: &[&str] = &[
    "transfer", "deposit", "pay", "mint", "send", "withdraw", "credit", "fund",
];

/// Parameter names that usually mean "the destination".
pub const DESTINATION_NAMES: &[&str] = &[
    "to",
    "dest",
    "destination",
    "recipient",
    "receiver",
    "beneficiary",
];

/// BELL002: flags a transfer-like contract function with a plain `Address` destination.
pub struct Bell002PlainAddressDestination;

impl Rule for Bell002PlainAddressDestination {
    fn meta(&self) -> RuleMeta {
        META
    }

    fn check_file(&self, file: &SourceFile, out: &mut Vec<Finding>) {
        if is_test_file(&file.relative_path) {
            return;
        }
        let aliases = type_aliases(&file.ast);
        for impl_block in contract_impls(&file.ast) {
            if attr_is_cfg_test(&impl_block.attrs) {
                continue;
            }
            for function in contract_functions(impl_block) {
                let function_name = function.sig.ident.to_string();
                if !TRANSFER_LIKE.contains(&function_name.as_str()) {
                    continue;
                }
                for (param_name, ty, span) in typed_params(&function.sig) {
                    if !DESTINATION_NAMES.contains(&param_name.as_str()) {
                        continue;
                    }
                    if type_last_segment(ty, &aliases).as_deref() != Some("Address") {
                        continue;
                    }
                    let message = format!(
                        "`{function_name}` takes `{param_name}` as a plain `Address`. The host rejects `W` (muxed contract) and `M` (muxed account) addresses. This is a compatibility warning: if the function should accept muxed addresses, take `MuxedAddress` instead."
                    );
                    out.push(Finding::from_meta(
                        &META,
                        Some(Location::from_span(file.relative_path.clone(), span)),
                        message,
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syn_util::source_file_for_test;

    fn check(source: &str) -> Vec<Finding> {
        check_at("src/lib.rs", source)
    }

    fn check_at(relative_path: &str, source: &str) -> Vec<Finding> {
        let mut file = source_file_for_test(source);
        file.relative_path = std::path::PathBuf::from(relative_path);
        let mut out = Vec::new();
        Bell002PlainAddressDestination.check_file(&file, &mut out);
        out
    }

    #[test]
    fn flags_deposit_with_plain_address_destination() {
        let findings = check(
            r#"
use soroban_sdk::{contract, contractimpl, Address, Env};

#[contract]
pub struct Vault;

#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: Address, amount: i128) {
        env.storage().persistent().set(&to, &amount);
    }
}
"#,
        );
        assert_eq!(findings.len(), 1);
        let finding = &findings[0];
        assert_eq!(finding.rule_id, "BELL002");
        assert_eq!(finding.severity, Severity::Warn);
        assert_eq!(finding.confidence, Confidence::Medium);
        assert!(finding.message.contains("`deposit`"));
        assert!(finding.message.contains("`to`"));
        assert!(finding.message.contains("compatibility warning"));
        let location = finding.location.as_ref().expect("location");
        assert_eq!(location.line, 9);
        assert_eq!(location.file.to_string_lossy(), "src/lib.rs");
    }

    #[test]
    fn flags_transfer_and_mint_with_destination_names() {
        let findings = check(
            r#"
#[contractimpl]
impl Token {
    pub fn transfer(env: Env, from: Address, to: soroban_sdk::Address, amount: i128) {}
    pub fn mint(env: Env, recipient: Address, amount: i128) {}
}
"#,
        );
        assert_eq!(findings.len(), 2);
        assert!(findings
            .iter()
            .any(|f| f.message.contains("`transfer`") && f.message.contains("`to`")));
        assert!(findings
            .iter()
            .any(|f| f.message.contains("`mint`") && f.message.contains("`recipient`")));
    }

    #[test]
    fn flags_aliased_address_type() {
        let findings = check(
            r#"
use soroban_sdk::Address as SorobanAddress;

#[contractimpl]
impl Vault {
    pub fn withdraw(env: Env, beneficiary: SorobanAddress, amount: i128) {}
}
"#,
        );
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn does_not_flag_muxed_address_destination() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {}
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn does_not_flag_non_destination_address_parameters() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, owner: Address, amount: i128) {}
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn does_not_flag_non_transfer_like_function_names() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn set_admin(env: Env, to: Address) {}
    pub fn balance_of(env: Env, account: Address) -> i128 { 0 }
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn does_not_flag_impls_without_contractimpl() {
        let findings = check(
            r#"
impl Vault {
    pub fn deposit(env: Env, to: Address, amount: i128) {}
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn does_not_flag_private_or_restricted_functions() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    fn deposit(env: Env, to: Address, amount: i128) {}
    pub(crate) fn pay(env: Env, to: Address, amount: i128) {}
}
"#,
        );
        assert!(findings.is_empty());
    }

    const MOCK_TOKEN: &str = r#"
use soroban_sdk::{contract, contractimpl, Address, Env};

#[contract]
pub struct MockToken;

#[contractimpl]
impl MockToken {
    pub fn mint(env: Env, to: Address, amount: i128) {}
    pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {}
}
"#;

    #[test]
    fn does_not_flag_mock_token_in_a_test_file() {
        assert!(check_at("src/lib.rs", MOCK_TOKEN).len() == 2);
        assert!(check_at("src/test.rs", MOCK_TOKEN).is_empty());
        assert!(check_at("src/tests.rs", MOCK_TOKEN).is_empty());
        assert!(check_at("src/mock_test.rs", MOCK_TOKEN).is_empty());
        assert!(check_at("src/mock_tests.rs", MOCK_TOKEN).is_empty());
        assert!(check_at("tests/mock_token.rs", MOCK_TOKEN).is_empty());
    }

    #[test]
    fn does_not_flag_mock_token_in_a_cfg_test_module() {
        let findings = check(
            r#"
use soroban_sdk::{contract, contractimpl, Address, Env};

#[cfg(test)]
mod tests {
    use super::*;

    #[contract]
    pub struct MockToken;

    #[contractimpl]
    impl MockToken {
        pub fn mint(env: Env, to: Address, amount: i128) {}
        pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {}
    }
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn does_not_flag_impl_block_behind_cfg_test() {
        let findings = check(
            r#"
#[cfg(test)]
#[contractimpl]
impl MockToken {
    pub fn mint(env: Env, to: Address, amount: i128) {}
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn still_flags_impl_block_behind_a_non_test_cfg() {
        let findings = check(
            r#"
#[cfg(feature = "test")]
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: Address, amount: i128) {}
}
"#,
        );
        assert_eq!(findings.len(), 1);
    }
}
