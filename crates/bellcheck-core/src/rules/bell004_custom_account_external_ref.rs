//! BELL004 custom-account-external-ref.
//!
//! Flags a custom account's `__check_auth` that handles contract-creation auth
//! contexts but has no `ContractExecutable::ExternalRef` arm. Under Protocol 28
//! (CAP-85) a deployment can use an external executable reference. Code built
//! with an older SDK panics when it unpacks that variant.
//!
//! Detection is narrow: only `__check_auth` functions in `#[contractimpl]`
//! blocks are read. Helpers it calls are not followed.

use syn::spanned::Spanned as _;
use syn::visit::Visit;

use crate::flow::ProjectAnalysis;
use crate::model::{Confidence, Finding, Location, RuleMeta, Severity};
use crate::project::SourceFile;
use crate::rules::Rule;
use crate::syn_util::{attr_is_cfg_test, contract_functions, contract_impls, is_test_file};

/// Metadata for BELL004.
pub const META: RuleMeta = RuleMeta {
    id: "BELL004",
    slug: "custom-account-external-ref",
    title: "Custom account does not handle external executable references",
    severity: Severity::Warn,
    confidence: Confidence::Medium,
    caps: &["CAP-85"],
    source_urls: &[
        "https://stellar.org/blog/developers/adapter-protocol-28-upgrade-guide",
        "https://github.com/stellar/rs-soroban-sdk/releases/tag/v28.0.0",
    ],
    rationale: "Under Protocol 28 (CAP-85) a custom account that authorizes contract creation receives a ContractExecutable::ExternalRef variant. A __check_auth that matches the executable without that arm cannot authorize, or panics on an older SDK.",
    fix_hint: "In __check_auth, add a match arm for ContractExecutable::ExternalRef and decide whether the account authorizes deployments from an executable reference.",
};

/// Context names that describe contract creation.
const CREATE_CONTEXT_NAMES: &[&str] = &[
    "CreateContractHostFn",
    "CreateContractWithCtorHostFn",
    "CreateContract",
];

/// BELL004: flags a custom account's `__check_auth` without an `ExternalRef` arm.
pub struct Bell004CustomAccountExternalRef;

impl Rule for Bell004CustomAccountExternalRef {
    fn meta(&self) -> RuleMeta {
        META
    }

    fn check_file(&self, file: &SourceFile, _analysis: &ProjectAnalysis, out: &mut Vec<Finding>) {
        if is_test_file(&file.relative_path) {
            return;
        }
        for impl_block in contract_impls(&file.ast) {
            if attr_is_cfg_test(&impl_block.attrs) {
                continue;
            }
            for function in contract_functions(impl_block) {
                if function.sig.ident != "__check_auth" {
                    continue;
                }
                let mut names = NameCollector::default();
                names.visit_block(&function.block);
                let handles_create = names
                    .names
                    .iter()
                    .any(|name| CREATE_CONTEXT_NAMES.contains(&name.as_str()));
                let inspects_executable = names
                    .names
                    .iter()
                    .any(|name| name == "ContractExecutable" || name == "executable");
                let handles_external_ref = names.names.iter().any(|name| name == "ExternalRef");
                if handles_create && inspects_executable && !handles_external_ref {
                    let message = "`__check_auth` handles contract-creation auth contexts but has no `ContractExecutable::ExternalRef` arm. Under Protocol 28 (CAP-85) a deployment can use an external executable reference. An older SDK panics when it unpacks that variant."
                        .to_string();
                    out.push(Finding::from_meta(
                        &META,
                        Some(Location::from_span(
                            file.relative_path.clone(),
                            function.sig.span(),
                        )),
                        message,
                    ));
                }
            }
        }
    }
}

#[derive(Default)]
struct NameCollector {
    names: Vec<String>,
}

impl<'ast> Visit<'ast> for NameCollector {
    fn visit_ident(&mut self, ident: &'ast proc_macro2::Ident) {
        self.names.push(ident.to_string());
    }

    fn visit_item(&mut self, _item: &'ast syn::Item) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syn_util::source_file_for_test;

    fn check(text: &str) -> Vec<Finding> {
        let file = source_file_for_test(text);
        let analysis = ProjectAnalysis::from_files(&[&file]);
        let mut out = Vec::new();
        Bell004CustomAccountExternalRef.check_file(&file, &analysis, &mut out);
        out
    }

    #[test]
    fn flags_create_contract_handling_without_external_ref_arm() {
        let findings = check(
            r#"
#[contractimpl]
impl CustomAccountInterface for Account {
    type Signature = ();
    type Error = Error;

    fn __check_auth(
        env: Env,
        signature_payload: Hash<32>,
        signature: (),
        auth_contexts: Vec<Context>,
    ) -> Result<(), Error> {
        for context in auth_contexts.iter() {
            if let Context::CreateContractHostFn(create) = context {
                match create.executable {
                    ContractExecutable::Wasm(_) => {}
                }
            }
        }
        Ok(())
    }
}
"#,
        );
        assert_eq!(findings.len(), 1);
        assert!(findings[0]
            .message
            .contains("ContractExecutable::ExternalRef"));
    }

    #[test]
    fn does_not_flag_when_external_ref_arm_is_present() {
        let findings = check(
            r#"
#[contractimpl]
impl CustomAccountInterface for Account {
    fn __check_auth(env: Env, auth_contexts: Vec<Context>) -> Result<(), Error> {
        for context in auth_contexts.iter() {
            if let Context::CreateContractWithCtorHostFn(create) = context {
                match create.executable {
                    ContractExecutable::Wasm(_) => {}
                    ContractExecutable::ExternalRef(_) => return Err(Error::Denied),
                }
            }
        }
        Ok(())
    }
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn does_not_flag_an_account_that_rejects_contract_creation() {
        let findings = check(
            r#"
#[contractimpl]
impl CustomAccountInterface for Account {
    fn __check_auth(env: Env, auth_contexts: Vec<Context>) -> Result<(), Error> {
        for context in auth_contexts.iter() {
            match context {
                Context::Contract(_) => {}
                Context::CreateContractHostFn(_) | Context::CreateContractWithCtorHostFn(_) => {
                    return Err(Error::UnsupportedContext);
                }
            }
        }
        Ok(())
    }
}
"#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn ignores_functions_that_are_not_check_auth() {
        let findings = check(
            r#"
#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, context: Context) {
        if let Context::CreateContractHostFn(_) = context {}
    }
}
"#,
        );
        assert!(findings.is_empty());
    }
}
