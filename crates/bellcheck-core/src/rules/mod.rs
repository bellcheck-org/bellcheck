//! Rule traits and the rule registry.
//!
//! Metadata is data (`RuleMeta`). Detection lives in the rule module and only
//! reads the in-memory project. Rules never read the clock, the environment,
//! the network or run processes.

use crate::flow::ProjectAnalysis;
use crate::model::{Finding, RuleMeta};
use crate::project::{Project, SourceFile};

/// A rule that checks one parsed source file.
pub trait Rule {
    /// Static metadata for the rule.
    fn meta(&self) -> RuleMeta;

    /// Check one file and push any findings.
    fn check_file(&self, file: &SourceFile, analysis: &ProjectAnalysis, out: &mut Vec<Finding>);
}

/// A rule that checks the whole project.
pub trait ProjectRule {
    /// Static metadata for the rule.
    fn meta(&self) -> RuleMeta;

    /// Check the project and push any findings.
    fn check_project(&self, project: &Project, out: &mut Vec<Finding>);
}

pub mod bell001_muxed_storage_key;
pub mod bell002_plain_address_destination;
pub mod bell002c_chain_plain_address_destination;
pub mod bell003_muxed_id_assumes_account;
pub mod bell004_custom_account_external_ref;
pub mod bell005_sdk_cli_mismatch;

/// The per-file rules, in a fixed order.
pub fn file_rules() -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(bell001_muxed_storage_key::Bell001MuxedStorageKey),
        Box::new(bell002_plain_address_destination::Bell002PlainAddressDestination),
        Box::new(bell003_muxed_id_assumes_account::Bell003MuxedIdAssumesAccount),
        Box::new(bell004_custom_account_external_ref::Bell004CustomAccountExternalRef),
    ]
}

/// The project rules, in a fixed order.
pub fn project_rules() -> Vec<Box<dyn ProjectRule>> {
    vec![Box::new(bell005_sdk_cli_mismatch::Bell005SdkCliMismatch)]
}

/// Metadata for the chain-mode rule (BELL002C). It runs on contract specs, not on files.
pub fn chain_rule_meta() -> Vec<RuleMeta> {
    vec![bell002c_chain_plain_address_destination::META]
}

/// Metadata for every registered rule, sorted by rule id.
pub fn all_rule_meta() -> Vec<RuleMeta> {
    let mut metas: Vec<RuleMeta> = file_rules()
        .iter()
        .map(|rule| rule.meta())
        .chain(project_rules().iter().map(|rule| rule.meta()))
        .chain(chain_rule_meta())
        .collect();
    metas.sort_by_key(|meta| meta.id);
    metas
}

/// Metadata for a registered rule id, if the rule is registered.
pub fn rule_meta(id: &str) -> Option<RuleMeta> {
    all_rule_meta().into_iter().find(|meta| meta.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_the_rules() {
        let ids: Vec<&str> = all_rule_meta().iter().map(|meta| meta.id).collect();
        assert_eq!(
            ids,
            vec!["BELL001", "BELL002", "BELL002C", "BELL003", "BELL004", "BELL005"]
        );
        assert!(rule_meta("BELL001").is_some());
        assert!(rule_meta("BELL999").is_none());
    }
}
