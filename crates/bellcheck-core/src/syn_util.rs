//! Shared helpers for reading `syn` syntax trees.
//!
//! Helpers exist only for what the rules need: finding `#[contractimpl]`
//! blocks, reading typed parameters, resolving the last segment of a type
//! with simple `use` aliases, and test support.

use std::collections::HashMap;

use syn::spanned::Spanned as _;
use syn::{Attribute, FnArg, ImplItem, Item, Pat, Type};

/// Returns true if one of `attrs` has `name` as its last path segment.
pub fn attr_named(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == name)
    })
}

/// The `impl` blocks in a file annotated with `#[contractimpl]`.
pub fn contract_impls(file: &syn::File) -> Vec<&syn::ItemImpl> {
    file.items
        .iter()
        .filter_map(|item| match item {
            Item::Impl(item_impl) if attr_named(&item_impl.attrs, "contractimpl") => {
                Some(item_impl)
            }
            _ => None,
        })
        .collect()
}

/// Public methods of a contract impl block. These are the functions the host exposes.
pub fn contract_functions(impl_block: &syn::ItemImpl) -> Vec<&syn::ImplItemFn> {
    impl_block
        .items
        .iter()
        .filter_map(|item| match item {
            ImplItem::Fn(function) if matches!(function.vis, syn::Visibility::Public(_)) => {
                Some(function)
            }
            _ => None,
        })
        .collect()
}

/// Typed parameters of a function as `(name, type, span)`.
///
/// Parameters with a non-identifier pattern (for example `(a, b): (u32, u32)`)
/// and `self` receivers are skipped.
pub fn typed_params(signature: &syn::Signature) -> Vec<(String, &Type, proc_macro2::Span)> {
    signature
        .inputs
        .iter()
        .filter_map(|arg| match arg {
            FnArg::Typed(pat_type) => {
                let Pat::Ident(ident) = pat_type.pat.as_ref() else {
                    return None;
                };
                Some((
                    ident.ident.to_string(),
                    pat_type.ty.as_ref(),
                    pat_type.span(),
                ))
            }
            FnArg::Receiver(_) => None,
        })
        .collect()
}

/// Local type names mapped to the real type name, from `use ... as ...` and
/// simple `type X = Y;` items in the same file.
pub fn type_aliases(file: &syn::File) -> HashMap<String, String> {
    let mut aliases = HashMap::new();
    for item in &file.items {
        match item {
            Item::Use(item_use) => collect_use_aliases(&item_use.tree, &mut aliases),
            Item::Type(item_type) => {
                if let Some(real) = type_last_segment_raw(&item_type.ty) {
                    let resolved = resolve_alias(&real, &aliases);
                    aliases.insert(item_type.ident.to_string(), resolved);
                }
            }
            _ => {}
        }
    }
    aliases
}

fn collect_use_aliases(tree: &syn::UseTree, aliases: &mut HashMap<String, String>) {
    match tree {
        syn::UseTree::Path(path) => collect_use_aliases(&path.tree, aliases),
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_use_aliases(item, aliases);
            }
        }
        syn::UseTree::Name(name) => {
            let name = name.ident.to_string();
            aliases.insert(name.clone(), name);
        }
        syn::UseTree::Rename(rename) => {
            aliases.insert(rename.rename.to_string(), rename.ident.to_string());
        }
        syn::UseTree::Glob(_) => {}
    }
}

fn resolve_alias(raw: &str, aliases: &HashMap<String, String>) -> String {
    let mut current = raw.to_string();
    for _ in 0..8 {
        match aliases.get(&current) {
            Some(next) if *next != current => current = next.clone(),
            _ => break,
        }
    }
    current
}

/// Last path segment of a type, with local aliases resolved. `&Address` becomes `Address`.
pub fn type_last_segment(ty: &Type, aliases: &HashMap<String, String>) -> Option<String> {
    let raw = type_last_segment_raw(ty)?;
    Some(resolve_alias(&raw, aliases))
}

fn type_last_segment_raw(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) if path.qself.is_none() => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        Type::Reference(reference) => type_last_segment_raw(&reference.elem),
        Type::Group(group) => type_last_segment_raw(&group.elem),
        Type::Paren(paren) => type_last_segment_raw(&paren.elem),
        _ => None,
    }
}

/// Test support shared by the rule unit tests.
#[cfg(test)]
pub(crate) fn source_file_for_test(text: &str) -> crate::project::SourceFile {
    crate::project::SourceFile {
        path: std::path::PathBuf::from("src/lib.rs"),
        relative_path: std::path::PathBuf::from("src/lib.rs"),
        ast: syn::parse_file(text).expect("test source must parse"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_use_aliases_and_type_aliases() {
        let file = syn::parse_file(
            r#"
use soroban_sdk::{Address as Dest, MuxedAddress as Muxed};
type Target = Dest;

fn f(to: Muxed, target: Target, plain: soroban_sdk::Address) {}
"#,
        )
        .expect("parse");
        let aliases = type_aliases(&file);

        let Item::Fn(function) = &file.items[2] else {
            panic!("expected a function");
        };
        let params = typed_params(&function.sig);
        assert_eq!(params.len(), 3);
        assert_eq!(
            type_last_segment(params[0].1, &aliases).as_deref(),
            Some("MuxedAddress")
        );
        assert_eq!(
            type_last_segment(params[1].1, &aliases).as_deref(),
            Some("Address")
        );
        assert_eq!(
            type_last_segment(params[2].1, &aliases).as_deref(),
            Some("Address")
        );
    }

    #[test]
    fn finds_only_annotated_contract_impls_and_public_functions() {
        let file = syn::parse_file(
            r#"
impl Plain {
    pub fn deposit(env: Env, to: Address) {}
}

#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: Address) {}
    fn helper(env: Env) {}
    pub(crate) fn hidden(env: Env) {}
}
"#,
        )
        .expect("parse");
        let impls = contract_impls(&file);
        assert_eq!(impls.len(), 1);
        let functions = contract_functions(impls[0]);
        let names: Vec<String> = functions.iter().map(|f| f.sig.ident.to_string()).collect();
        assert_eq!(names, vec!["deposit".to_string()]);
    }
}
