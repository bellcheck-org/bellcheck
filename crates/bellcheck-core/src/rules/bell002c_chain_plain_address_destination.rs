//! BELL002C chain-plain-address-destination.
//!
//! The BELL002 check, run on the contract spec read from a deployed contract.
//! It reads only function and input names and the spec types (`Address` or
//! `MuxedAddress`). Source code is not needed.

use crate::model::{Confidence, Finding, Location, RuleMeta, Severity};
use crate::project::Project;
use crate::rules::bell002_plain_address_destination::{
    DESTINATION_NAMES, FALLBACK_DESTINATION_NAMES, TRANSFER_LIKE,
};
use crate::syn_util::{
    attr_is_cfg_test, contract_functions, contract_impls, is_test_file, typed_params,
};

/// Metadata for BELL002C.
pub const META: RuleMeta = RuleMeta {
    id: "BELL002C",
    slug: "chain-plain-address-destination",
    title: "Deployed contract destination taken as a plain Address",
    severity: Severity::Warn,
    confidence: Confidence::Medium,
    caps: &["CAP-84"],
    source_urls: &[
        "https://stellar.org/blog/developers/bell-protocol-30-upgrade-guide",
        "https://stellar.org/blog/developers/soroban-rust-sdk-v30",
    ],
    rationale: "Under Protocol 30 a deployed function declared with a plain Address rejects W (muxed contract) and M (muxed account) addresses. The spec shows the parameter type without source code. This is a compatibility warning, not a bug.",
    fix_hint: "If the contract should accept muxed addresses, change the destination parameter to MuxedAddress in the source and redeploy. If the contract never wants muxed addresses, no change is needed.",
};

/// One input of a deployed function, as read from the contract spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecInput {
    /// Parameter name from the spec.
    pub name: String,
    /// True when the spec type is `Address`.
    pub is_plain_address: bool,
    /// True when the spec type is `MuxedAddress`.
    pub is_muxed_address: bool,
}

/// One function of a deployed contract, as read from the contract spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecFunction {
    /// Function name from the spec.
    pub name: String,
    /// Function inputs from the spec.
    pub inputs: Vec<SpecInput>,
}

/// Run the BELL002 rules on deployed contract functions.
///
/// When `source` is given, each finding is matched to the function parameter in
/// the local source and gets a file and line. Without source, findings have no
/// location.
pub fn check_spec(
    contract_id: &str,
    functions: &[SpecFunction],
    source: Option<&Project>,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    for function in functions {
        if !TRANSFER_LIKE.contains(&function.name.as_str()) {
            continue;
        }
        let has_muxed_param = function.inputs.iter().any(|input| input.is_muxed_address);
        let address_params: Vec<&SpecInput> = function
            .inputs
            .iter()
            .filter(|input| input.is_plain_address)
            .collect();
        let has_strong_name = address_params
            .iter()
            .any(|input| DESTINATION_NAMES.contains(&input.name.as_str()));
        let destination_names = if has_strong_name || has_muxed_param {
            DESTINATION_NAMES
        } else {
            FALLBACK_DESTINATION_NAMES
        };
        for input in address_params {
            if !destination_names.contains(&input.name.as_str()) {
                continue;
            }
            let message = format!(
                "Review prompt (compatibility, not a bug): deployed contract `{contract_id}` function `{}` takes `{}` as a plain `Address`, so the host rejects `W` (muxed contract) and `M` (muxed account) addresses. Check whether the source should take `MuxedAddress`.",
                function.name, input.name
            );
            let location =
                source.and_then(|project| locate_param(project, &function.name, &input.name));
            findings.push(Finding::from_meta(&META, location, message));
        }
    }
    findings
}

/// Find the source span of a function parameter in a loaded project.
fn locate_param(project: &Project, function_name: &str, param_name: &str) -> Option<Location> {
    for file in &project.files {
        if is_test_file(&file.relative_path) {
            continue;
        }
        for impl_block in contract_impls(&file.ast) {
            if attr_is_cfg_test(&impl_block.attrs) {
                continue;
            }
            for function in contract_functions(impl_block) {
                if function.sig.ident != function_name {
                    continue;
                }
                for (name, _, span) in typed_params(&function.sig) {
                    if name == param_name {
                        return Some(Location::from_span(file.relative_path.clone(), span));
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str, plain: bool, muxed: bool) -> SpecInput {
        SpecInput {
            name: name.to_string(),
            is_plain_address: plain,
            is_muxed_address: muxed,
        }
    }

    fn function(name: &str, inputs: Vec<SpecInput>) -> SpecFunction {
        SpecFunction {
            name: name.to_string(),
            inputs,
        }
    }

    #[test]
    fn flags_a_plain_address_destination() {
        let functions = vec![function(
            "deposit",
            vec![input("to", true, false), input("amount", false, false)],
        )];
        let findings = check_spec("CABC", &functions, None);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "BELL002C");
        assert!(findings[0].location.is_none());
        assert!(findings[0].message.contains("`deposit`"));
        assert!(findings[0].message.contains("`to`"));
    }

    #[test]
    fn does_not_flag_a_muxed_destination() {
        let functions = vec![function(
            "deposit",
            vec![input("to", false, true), input("amount", false, false)],
        )];
        assert!(check_spec("CABC", &functions, None).is_empty());
    }

    #[test]
    fn does_not_flag_weak_names_when_a_strong_name_is_present() {
        let functions = vec![function(
            "transfer",
            vec![
                input("from", true, false),
                input("to", true, false),
                input("amount", false, false),
            ],
        )];
        let findings = check_spec("CABC", &functions, None);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("`to`"));
        assert!(!findings[0].message.contains("`from`"));
    }

    #[test]
    fn ignores_functions_that_are_not_transfer_like() {
        let functions = vec![function("set_admin", vec![input("admin", true, false)])];
        assert!(check_spec("CABC", &functions, None).is_empty());
    }

    #[test]
    fn matches_a_finding_to_a_source_line_when_source_is_given() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join("src")).expect("create dir");
        std::fs::write(
            dir.path().join("src/lib.rs"),
            "use soroban_sdk::Address;\n#[contractimpl]\nimpl Vault {\n    pub fn deposit(env: Env, to: Address, amount: i128) {}\n}\n",
        )
        .expect("write source");
        let project = Project::load(dir.path(), None).expect("load");
        let functions = vec![function(
            "deposit",
            vec![input("to", true, false), input("amount", false, false)],
        )];
        let findings = check_spec("CABC", &functions, Some(&project));
        assert_eq!(findings.len(), 1);
        let location = findings[0].location.as_ref().expect("location");
        assert_eq!(location.file.to_string_lossy(), "src/lib.rs");
        assert_eq!(location.line, 4);
    }
}
