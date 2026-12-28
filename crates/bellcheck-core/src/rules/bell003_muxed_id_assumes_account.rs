//! BELL003 muxed-id-assumes-account.
//!
//! Flags reads of `MuxedAddress::id()` on a value known to be a `MuxedAddress`.
//! Protocol 30 (CAP-84) allows a muxed address with an id to be a contract
//! (`W...`), not only an account (`M...`). A contract that reads `id()` must
//! not assume the base address is an account. The finding is a review prompt,
//! not a bug: the id is fine in events and in stored attribution data. Use
//! `address()` for the address that holds a balance or authorizes.
//!
//! Detection is per function and by variable name, like BELL001. Only `.id()`
//! calls on parameters typed `MuxedAddress` or locals bound from them are
//! flagged. An `.id()` call used directly as a struct field value (the event
//! pattern, for example `to_muxed_id: to.id()`) is not flagged. Helper
//! functions and other types are not followed.

use std::collections::{HashMap, HashSet};

use syn::spanned::Spanned as _;
use syn::visit::{self, Visit};
use syn::{Expr, ImplItem, Item, Local, Pat, Signature};

use crate::model::{Confidence, Finding, Location, RuleMeta, Severity};
use crate::project::SourceFile;
use crate::rules::Rule;
use crate::syn_util::{
    attr_is_cfg_test, is_test_file, type_aliases, type_last_segment, typed_params,
};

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

    fn check_file(&self, file: &SourceFile, out: &mut Vec<Finding>) {
        if is_test_file(&file.relative_path) {
            return;
        }
        let aliases = type_aliases(&file.ast);
        let mut hits: Vec<(proc_macro2::Span, String)> = Vec::new();
        for item in &file.ast.items {
            match item {
                Item::Fn(function) => {
                    if attr_is_cfg_test(&function.attrs) {
                        continue;
                    }
                    collect_hits(&function.sig, &function.block, &aliases, &mut hits);
                }
                Item::Impl(item_impl) => {
                    if attr_is_cfg_test(&item_impl.attrs) {
                        continue;
                    }
                    for impl_item in &item_impl.items {
                        if let ImplItem::Fn(function) = impl_item {
                            collect_hits(&function.sig, &function.block, &aliases, &mut hits);
                        }
                    }
                }
                _ => {}
            }
        }
        for (span, name) in hits {
            let message = format!(
                "Review prompt: `{name}.id()` is read. In Protocol 30 a muxed address with an id can be an account (`M...`) or a contract (`W...`), so do not assume the base is an account. Use `{name}.address()` for the address that holds a balance or authorizes; keep `{name}.id()` for events and attribution."
            );
            out.push(Finding::from_meta(
                &META,
                Some(Location::from_span(file.relative_path.clone(), span)),
                message,
            ));
        }
    }
}

fn collect_hits(
    signature: &Signature,
    block: &syn::Block,
    aliases: &HashMap<String, String>,
    hits: &mut Vec<(proc_macro2::Span, String)>,
) {
    let mut visitor = IdVisitor {
        aliases,
        tracked: HashSet::new(),
        hits,
    };
    for (name, ty, _span) in typed_params(signature) {
        if type_last_segment(ty, aliases).as_deref() == Some("MuxedAddress") {
            visitor.tracked.insert(name);
        }
    }
    visitor.visit_block(block);
}

struct IdVisitor<'a> {
    aliases: &'a HashMap<String, String>,
    tracked: HashSet<String>,
    hits: &'a mut Vec<(proc_macro2::Span, String)>,
}

impl<'ast> Visit<'ast> for IdVisitor<'_> {
    fn visit_local(&mut self, local: &'ast Local) {
        let typed_muxed = match &local.pat {
            Pat::Type(pat_type) => {
                type_last_segment(&pat_type.ty, self.aliases).as_deref() == Some("MuxedAddress")
            }
            _ => false,
        };
        let bound_muxed = local
            .init
            .as_ref()
            .and_then(|init| tracked_name(&init.expr, &self.tracked))
            .is_some();
        if typed_muxed || bound_muxed {
            collect_pattern_names(&local.pat, &mut self.tracked);
        }
        visit::visit_local(self, local);
    }

    fn visit_expr_struct(&mut self, expr: &'ast syn::ExprStruct) {
        for field in &expr.fields {
            if !is_direct_id_call(&field.expr, &self.tracked) {
                self.visit_expr(&field.expr);
            }
        }
        if let Some(rest) = &expr.rest {
            self.visit_expr(rest);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if let Some(name) = tracked_id_receiver(call, &self.tracked) {
            self.hits.push((call.span(), name));
        }
        if is_events_publish(call) {
            // `env.events().publish(topics, data)` sends the id to an event, which
            // is the intended use. Do not flag `.id()` inside its arguments.
            return;
        }
        visit::visit_expr_method_call(self, call);
    }
}

/// True for `env.events().publish(...)`, the SDK event publish call.
fn is_events_publish(call: &syn::ExprMethodCall) -> bool {
    call.method == "publish"
        && matches!(
            &*call.receiver,
            Expr::MethodCall(inner) if inner.method == "events" && inner.args.is_empty()
        )
}

fn tracked_id_receiver(call: &syn::ExprMethodCall, tracked: &HashSet<String>) -> Option<String> {
    if call.method == "id" && call.args.is_empty() {
        tracked_name(&call.receiver, tracked)
    } else {
        None
    }
}

fn is_direct_id_call(expr: &Expr, tracked: &HashSet<String>) -> bool {
    match expr {
        Expr::MethodCall(call) => tracked_id_receiver(call, tracked).is_some(),
        Expr::Paren(paren) => is_direct_id_call(&paren.expr, tracked),
        Expr::Group(group) => is_direct_id_call(&group.expr, tracked),
        _ => false,
    }
}

/// Return the tracked variable name used as the receiver, through `clone()`.
fn tracked_name(expr: &Expr, tracked: &HashSet<String>) -> Option<String> {
    match expr {
        Expr::Path(path) => path
            .path
            .get_ident()
            .map(|ident| ident.to_string())
            .filter(|name| tracked.contains(name)),
        Expr::Reference(reference) => tracked_name(&reference.expr, tracked),
        Expr::Paren(paren) => tracked_name(&paren.expr, tracked),
        Expr::Group(group) => tracked_name(&group.expr, tracked),
        Expr::MethodCall(method) if method.method == "clone" && method.args.is_empty() => {
            tracked_name(&method.receiver, tracked)
        }
        _ => None,
    }
}

fn collect_pattern_names(pat: &Pat, out: &mut HashSet<String>) {
    match pat {
        Pat::Ident(ident) => {
            out.insert(ident.ident.to_string());
        }
        Pat::Type(pat_type) => collect_pattern_names(&pat_type.pat, out),
        Pat::Paren(paren) => collect_pattern_names(&paren.pat, out),
        Pat::Reference(reference) => collect_pattern_names(&reference.pat, out),
        Pat::Tuple(tuple) => tuple
            .elems
            .iter()
            .for_each(|elem| collect_pattern_names(elem, out)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syn_util::source_file_for_test;

    fn check(source: &str) -> Vec<Finding> {
        let file = source_file_for_test(source);
        let mut out = Vec::new();
        Bell003MuxedIdAssumesAccount.check_file(&file, &mut out);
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
        let mut out = Vec::new();
        Bell003MuxedIdAssumesAccount.check_file(&file, &mut out);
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
