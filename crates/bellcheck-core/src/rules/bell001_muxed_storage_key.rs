//! BELL001 muxed-storage-key.
//!
//! Flags a `MuxedAddress` value used as a storage key. Under Protocol 30
//! (CAP-84) a muxed contract address cannot be a storage key and the host traps.
//! The fix is to key by `to.address()` and publish `to.id()` in events.
//!
//! Detection is per function and by variable name. See `docs/RULES.md` and
//! `docs/LIMITS.md` for the exact rule and its known blind spots.

use std::collections::{HashMap, HashSet};

use syn::spanned::Spanned as _;
use syn::visit::{self, Visit};
use syn::{Expr, ImplItem, Item, Local, Pat, Signature};

use crate::model::{Confidence, Finding, Location, RuleMeta, Severity};
use crate::project::SourceFile;
use crate::rules::Rule;
use crate::syn_util::{type_aliases, type_last_segment, typed_params};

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

const STORAGE_TIERS: [&str; 3] = ["persistent", "instance", "temporary"];
const STORAGE_METHODS: [&str; 5] = ["get", "set", "has", "remove", "extend_ttl"];

/// BELL001: flags a `MuxedAddress` value used as a storage key.
pub struct Bell001MuxedStorageKey;

impl Rule for Bell001MuxedStorageKey {
    fn meta(&self) -> RuleMeta {
        META
    }

    fn check_file(&self, file: &SourceFile, out: &mut Vec<Finding>) {
        let aliases = type_aliases(&file.ast);
        let mut hits: Vec<(proc_macro2::Span, String)> = Vec::new();
        for item in &file.ast.items {
            match item {
                Item::Fn(function) => {
                    collect_hits(&function.sig, &function.block, &aliases, &mut hits);
                }
                Item::Impl(item_impl) => {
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
                "Storage key mentions `{name}`, which is a `MuxedAddress`. The host traps when a muxed contract address (`W...`) is in a storage key. Store under `{name}.address()` and publish `{name}.id()` in events."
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
    let mut visitor = StorageKeyVisitor {
        aliases,
        tracked: HashSet::new(),
        handles: HashSet::new(),
        hits,
    };
    for (name, ty, _span) in typed_params(signature) {
        if type_last_segment(ty, aliases).as_deref() == Some("MuxedAddress") {
            visitor.tracked.insert(name);
        }
    }
    visitor.visit_block(block);
}

struct StorageKeyVisitor<'a> {
    aliases: &'a HashMap<String, String>,
    tracked: HashSet<String>,
    handles: HashSet<String>,
    hits: &'a mut Vec<(proc_macro2::Span, String)>,
}

impl<'ast> Visit<'ast> for StorageKeyVisitor<'_> {
    fn visit_block(&mut self, block: &'ast syn::Block) {
        let outer = (self.tracked.clone(), self.handles.clone());
        visit::visit_block(self, block);
        (self.tracked, self.handles) = outer;
    }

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
            .and_then(|init| mentions_tracked(&init.expr, &self.tracked))
            .is_some();
        // The initializer still sees the previous binding.
        visit::visit_local(self, local);
        let mut names = HashSet::new();
        collect_pattern_names(&local.pat, &mut names);
        for name in names {
            self.handles.remove(&name);
            if typed_muxed || bound_muxed {
                self.tracked.insert(name);
            } else {
                self.tracked.remove(&name);
            }
        }
        if let Pat::Ident(binding) = &local.pat {
            if binding.mutability.is_none()
                && binding.subpat.is_none()
                && local
                    .init
                    .as_ref()
                    .is_some_and(|init| is_storage_tier(&init.expr))
            {
                self.handles.insert(binding.ident.to_string());
            }
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if let Some(key) = storage_key(call, &self.handles) {
            if let Some(name) = mentions_tracked(key, &self.tracked) {
                self.hits.push((key.span(), name));
            }
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn storage_key<'a>(call: &'a syn::ExprMethodCall, handles: &HashSet<String>) -> Option<&'a Expr> {
    if !STORAGE_METHODS.contains(&call.method.to_string().as_str()) {
        return None;
    }
    let known = match call.receiver.as_ref() {
        Expr::Path(path) => path
            .path
            .get_ident()
            .is_some_and(|id| handles.contains(&id.to_string())),
        receiver => is_storage_tier(receiver),
    };
    if known {
        call.args.first()
    } else {
        None
    }
}

fn is_storage_tier(expr: &Expr) -> bool {
    let Expr::MethodCall(tier) = expr else {
        return false;
    };
    tier.args.is_empty()
        && STORAGE_TIERS.contains(&tier.method.to_string().as_str())
        && matches!(tier.receiver.as_ref(), Expr::MethodCall(call) if call.method == "storage" && call.args.is_empty())
}

/// Return the first tracked local name used inside `expr`, if any.
///
/// `to.address()` is never flagged: the base address is the recommended fix.
/// Tuple, array, struct and constructor expressions are searched.
fn mentions_tracked(expr: &Expr, tracked: &HashSet<String>) -> Option<String> {
    match expr {
        Expr::Path(path) => path
            .path
            .get_ident()
            .map(|ident| ident.to_string())
            .filter(|name| tracked.contains(name)),
        Expr::Reference(reference) => mentions_tracked(&reference.expr, tracked),
        Expr::Paren(paren) => mentions_tracked(&paren.expr, tracked),
        Expr::Group(group) => mentions_tracked(&group.expr, tracked),
        Expr::Tuple(tuple) => tuple
            .elems
            .iter()
            .find_map(|elem| mentions_tracked(elem, tracked)),
        Expr::Array(array) => array
            .elems
            .iter()
            .find_map(|elem| mentions_tracked(elem, tracked)),
        Expr::Struct(structure) => structure
            .fields
            .iter()
            .find_map(|field| mentions_tracked(&field.expr, tracked)),
        Expr::Call(call) => {
            if is_constructor_path(&call.func) {
                call.args
                    .iter()
                    .find_map(|arg| mentions_tracked(arg, tracked))
            } else {
                None
            }
        }
        Expr::MethodCall(method) => match method.method.to_string().as_str() {
            "address" => None,
            "clone" | "to_val" | "as_val" => mentions_tracked(&method.receiver, tracked),
            _ => None,
        },
        _ => None,
    }
}

/// True when `func` looks like a tuple-struct or enum-variant constructor
/// (last path segment starts with an uppercase letter), not a helper function.
fn is_constructor_path(func: &Expr) -> bool {
    match func {
        Expr::Path(path) => path
            .path
            .segments
            .last()
            .and_then(|segment| segment.ident.to_string().chars().next())
            .is_some_and(char::is_uppercase),
        _ => false,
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
        Pat::Slice(slice) => slice
            .elems
            .iter()
            .for_each(|elem| collect_pattern_names(elem, out)),
        Pat::Tuple(tuple) => tuple
            .elems
            .iter()
            .for_each(|elem| collect_pattern_names(elem, out)),
        Pat::Struct(structure) => structure
            .fields
            .iter()
            .for_each(|field| collect_pattern_names(&field.pat, out)),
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
        Bell001MuxedStorageKey.check_file(&file, &mut out);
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
    fn does_not_follow_helper_function_calls() {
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
    fn local_handles_cover_all_storage_tiers() {
        for tier in ["persistent", "instance", "temporary"] {
            let hits = check(&format!(
                "fn f(env: Env,to: MuxedAddress) {{
                let store = env.storage().{tier}();
                store.set(&to, &1);
                store.get(&(0,to));
            }}"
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
}
