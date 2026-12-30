//! BELL002 plain-address-destination.
//!
//! Flags a transfer-like contract function whose destination parameter is a
//! plain `Address`. Under Protocol 30 the host rejects `W` (muxed contract) and
//! `M` (muxed account) addresses for such a parameter. A function declared with
//! `MuxedAddress` accepts both.
//!
//! This is a compatibility warning, not a bug. A contract that never wants muxed
//! addresses needs no change.

use syn::spanned::Spanned as _;
use syn::Type;

use crate::flow::ProjectAnalysis;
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
/// These are checked first in every transfer-like function.
pub const DESTINATION_NAMES: &[&str] = &[
    "to",
    "dest",
    "destination",
    "recipient",
    "receiver",
    "beneficiary",
];

/// Weaker parameter names that can mean the destination when the function has
/// no strong destination name. `from` is usually the source, but some contracts
/// use it for the account that receives a withdrawal (seen on `blend-contracts`
/// `backstop::withdraw`). `user` and `account` are often the receiving account.
pub const FALLBACK_DESTINATION_NAMES: &[&str] = &["from", "user", "account"];

/// BELL002: flags a transfer-like contract function with a plain `Address` destination.
pub struct Bell002PlainAddressDestination;

impl Rule for Bell002PlainAddressDestination {
    fn meta(&self) -> RuleMeta {
        META
    }

    fn check_file(&self, file: &SourceFile, _analysis: &ProjectAnalysis, out: &mut Vec<Finding>) {
        for flagged in flagged_params(file) {
            let trait_note = if flagged.trait_impl {
                " The signature comes from a trait, so the trait must change too."
            } else {
                ""
            };
            let message = format!(
                "Review prompt (compatibility, not a bug): `{}` takes `{}` as a plain `Address`, so the host rejects `W` (muxed contract) and `M` (muxed account) addresses. Check by hand whether this parameter should accept muxed addresses; if yes, take `MuxedAddress` instead.{trait_note}",
                flagged.function_name, flagged.param_name
            );
            out.push(Finding::from_meta(
                &META,
                Some(Location::from_span(
                    file.relative_path.clone(),
                    flagged.span,
                )),
                message,
            ));
        }
    }
}

/// A destination parameter flagged by BELL002. Shared by the rule and the
/// opt-in review fix so both read the same selection.
pub(crate) struct FlaggedParam<'a> {
    /// Name of the contract function.
    pub function_name: String,
    /// Name of the destination parameter.
    pub param_name: String,
    /// Span of the parameter declaration, used for the finding location.
    pub span: proc_macro2::Span,
    /// Span of the parameter type, used for the type edit.
    pub type_span: proc_macro2::Span,
    /// True when the signature comes from a trait impl.
    pub trait_impl: bool,
    /// True when the parameter type is written as a plain `Address` path.
    pub raw_address: bool,
    /// Function body, used to skip functions that read `.id()` on the parameter.
    pub function_block: &'a syn::Block,
}

/// Contract functions and destination parameters that BELL002 flags.
pub(crate) fn flagged_params(file: &SourceFile) -> Vec<FlaggedParam<'_>> {
    let mut flagged = Vec::new();
    if is_test_file(&file.relative_path) {
        return flagged;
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
            let all_params = typed_params(&function.sig);
            // A function that already takes a `MuxedAddress` has its muxed
            // destination covered, so weak names such as `from` are not
            // treated as the destination there.
            let has_muxed_param = all_params.iter().any(|(_, ty, _)| {
                type_last_segment(ty, &aliases).as_deref() == Some("MuxedAddress")
            });
            let address_params: Vec<_> = all_params
                .into_iter()
                .filter(|(_, ty, _)| type_last_segment(ty, &aliases).as_deref() == Some("Address"))
                .collect();
            let has_strong_name = address_params
                .iter()
                .any(|(name, _, _)| DESTINATION_NAMES.contains(&name.as_str()));
            let destination_names = if has_strong_name || has_muxed_param {
                DESTINATION_NAMES
            } else {
                FALLBACK_DESTINATION_NAMES
            };
            for (param_name, ty, span) in address_params {
                if !destination_names.contains(&param_name.as_str()) {
                    continue;
                }
                let raw_address = match ty {
                    Type::Path(path) if path.qself.is_none() => path
                        .path
                        .segments
                        .last()
                        .is_some_and(|segment| segment.ident == "Address"),
                    _ => false,
                };
                flagged.push(FlaggedParam {
                    function_name: function_name.clone(),
                    param_name,
                    span,
                    type_span: ty.span(),
                    trait_impl: impl_block.trait_.is_some(),
                    raw_address,
                    function_block: &function.block,
                });
            }
        }
    }
    flagged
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
        let analysis = ProjectAnalysis::from_files(&[&file]);
        let mut out = Vec::new();
        Bell002PlainAddressDestination.check_file(&file, &analysis, &mut out);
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
        assert!(finding.message.contains("Review prompt"));
        assert!(finding.message.contains("not a bug"));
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
    fn flags_weak_destination_names_when_no_strong_name_is_present() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn withdraw(env: Env, from: Address, pool_address: Address, amount: i128) {}
    pub fn deposit(env: Env, user: Address, amount: i128) {}
    pub fn credit(env: Env, account: Address, amount: i128) {}
}
"#,
        );
        assert_eq!(findings.len(), 3);
        assert!(findings
            .iter()
            .any(|f| f.message.contains("`withdraw`") && f.message.contains("`from`")));
        assert!(findings
            .iter()
            .any(|f| f.message.contains("`deposit`") && f.message.contains("`user`")));
        assert!(findings
            .iter()
            .any(|f| f.message.contains("`credit`") && f.message.contains("`account`")));
    }

    #[test]
    fn does_not_flag_from_when_a_strong_destination_name_is_present() {
        let findings = check(
            r#"
#[contractimpl]
impl Token {
    pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {}
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`to`"));
        assert!(!findings[0].message.contains("`from`"));
    }

    #[test]
    fn does_not_flag_from_when_the_function_takes_a_muxed_destination() {
        let findings = check(
            r#"
#[contractimpl]
impl Token {
    pub fn transfer(env: Env, from: Address, to_muxed: MuxedAddress, amount: i128) {}
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn prefers_strong_names_when_an_account_parameter_is_also_present() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, account: Address, to: Address, amount: i128) {}
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`deposit`"));
        assert!(findings[0].message.contains("`to`"));
    }

    #[test]
    fn flags_strong_destination_name_in_a_trait_impl() {
        let findings = check(
            r#"
pub trait Nft {
    fn transfer(e: &Env, from: Address, to: Address, token_id: u32);
}

#[contractimpl]
impl Nft for NftContract {
    fn transfer(e: &Env, from: Address, to: Address, token_id: u32) {}
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("Review prompt"));
        assert!(findings[0].message.contains("`transfer`"));
        assert!(findings[0].message.contains("`to`"));
        assert!(findings[0].message.contains("comes from a trait"));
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
    fn flags_backstop_style_trait_impl_withdraw_from_address() {
        let findings = check(
            r#"
pub trait Backstop {
    fn withdraw(e: Env, from: Address, pool_address: Address, amount: i128) -> i128;
}

#[contractimpl]
impl Backstop for BackstopContract {
    fn withdraw(e: Env, from: Address, pool_address: Address, amount: i128) -> i128 {
        0
    }
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`withdraw`"));
        assert!(findings[0].message.contains("`from`"));
        let location = findings[0].location.as_ref().expect("location");
        assert_eq!(location.line, 8);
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
