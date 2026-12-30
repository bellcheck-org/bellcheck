//! Value-flow analysis shared by BELL001, BELL003 and the auto-fix module.
//!
//! The analysis follows `MuxedAddress` values through:
//!
//! - local bindings, tuples, arrays and struct constructors
//! - struct fields, using struct definitions from the whole scanned tree
//! - helper functions and methods, using return summaries built by a fixed-point pass
//! - simple local `macro_rules!` definitions (single arm, no repetition)
//!
//! It is deliberately small and conservative. A value is marked as tainted only
//! when the code shows a path from a `MuxedAddress` parameter, field or return
//! type. Unknown calls and unknown fields do not make a value tainted.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use proc_macro2::{Delimiter, Group, Span, TokenStream, TokenTree};
use syn::spanned::Spanned as _;
use syn::visit::{self, Visit};
use syn::{Expr, ExprMacro, ImplItem, Item, Local, Pat, Signature, Stmt, StmtMacro, Type};

use crate::project::SourceFile;
use crate::syn_util::{
    attr_is_cfg_test, is_test_file, type_aliases, type_last_segment, typed_params,
};

/// A source replacement proposed by the analysis. Spans point at the scanned file.
#[derive(Debug, Clone)]
pub struct FixSite {
    /// Span of the text to replace.
    pub span: Span,
    /// Replacement text.
    pub replacement: String,
}

/// One hit found by the flow engine.
#[derive(Debug, Clone)]
pub struct FlowHit {
    /// Location of the finding.
    pub span: Span,
    /// Name shown in the message, for example `to` or `key`.
    pub name: String,
    /// Safe edits for this hit. Empty when no safe edit is known.
    pub fixes: Vec<FixSite>,
}

/// A parsed `macro_rules!` definition with simple `$name` parameters.
#[derive(Debug, Clone)]
struct MacroDef {
    params: Vec<String>,
    body: TokenStream,
}

/// Static information about a struct in the scanned tree.
#[derive(Debug, Clone, Default)]
struct StructInfo {
    /// Fields whose type is `MuxedAddress` or a struct that contains one.
    muxed_fields: HashSet<String>,
    /// Field name to resolved type name.
    field_types: HashMap<String, Option<String>>,
    /// True when any field is or contains a `MuxedAddress`.
    contains_muxed: bool,
}

/// What a helper function returns for tainted inputs.
#[derive(Debug, Clone, Default)]
struct FnSummary {
    params: usize,
    /// Impl type name for a method or associated function, `None` for a free function.
    owner: Option<String>,
    return_type_name: Option<String>,
    /// The function body returns a value that contains a muxed address even
    /// when no parameter is tainted.
    unconditional: bool,
    /// Parameter indices whose taint flows to the return value.
    depends_on: Vec<usize>,
}

/// How a call should be matched to function summaries.
#[derive(Debug, Clone, Copy)]
enum LookupKind<'a> {
    Free,
    Associated(&'a str),
    Method(Option<&'a str>),
}

/// Project-wide facts used by the flow engine.
#[derive(Debug, Default)]
pub struct ProjectAnalysis {
    macros: HashMap<String, Vec<MacroDef>>,
    structs: HashMap<String, StructInfo>,
    functions: HashMap<String, Vec<FnSummary>>,
}

struct FunctionDef<'a> {
    file: &'a SourceFile,
    name: String,
    owner: Option<String>,
    aliases: HashMap<String, String>,
    sig: &'a Signature,
    block: &'a syn::Block,
}

impl ProjectAnalysis {
    /// Build the analysis from all files in a loaded project.
    pub fn build(project: &crate::project::Project) -> Self {
        let files: Vec<&SourceFile> = project.files.iter().collect();
        Self::from_files(&files)
    }

    /// Build the analysis from a list of parsed files.
    pub fn from_files(files: &[&SourceFile]) -> Self {
        let file_aliases: Vec<HashMap<String, String>> =
            files.iter().map(|file| type_aliases(&file.ast)).collect();

        let mut macros: HashMap<String, Vec<MacroDef>> = HashMap::new();
        let mut structs: HashMap<String, StructInfo> = HashMap::new();

        for (file, aliases) in files.iter().zip(&file_aliases) {
            for item in &file.ast.items {
                match item {
                    Item::Macro(item_macro) => {
                        if item_macro.mac.path.is_ident("macro_rules") {
                            if let Some(name) = &item_macro.ident {
                                if let Some(def) = parse_macro_def(&item_macro.mac.tokens) {
                                    macros.entry(name.to_string()).or_default().push(def);
                                }
                            }
                        }
                    }
                    Item::Struct(item_struct) => {
                        let mut info = StructInfo::default();
                        match &item_struct.fields {
                            syn::Fields::Named(named) => {
                                for field in &named.named {
                                    let field_name = field
                                        .ident
                                        .as_ref()
                                        .map(ToString::to_string)
                                        .unwrap_or_default();
                                    let ty_name = type_last_segment(&field.ty, aliases);
                                    info.field_types.insert(field_name, ty_name);
                                }
                            }
                            syn::Fields::Unnamed(unnamed) => {
                                for (index, field) in unnamed.unnamed.iter().enumerate() {
                                    let ty_name = type_last_segment(&field.ty, aliases);
                                    info.field_types.insert(index.to_string(), ty_name);
                                }
                            }
                            syn::Fields::Unit => {}
                        }
                        structs.insert(item_struct.ident.to_string(), info);
                    }
                    _ => {}
                }
            }
        }

        // Propagate muxed fields through nested structs until nothing changes.
        for _ in 0..8 {
            let snapshot: HashMap<String, bool> = structs
                .iter()
                .map(|(name, info)| (name.clone(), info.contains_muxed))
                .collect();
            let mut changed = false;
            for info in structs.values_mut() {
                for (field, ty_name) in &info.field_types {
                    let muxed = ty_name.as_deref().is_some_and(|name| {
                        name == "MuxedAddress" || snapshot.get(name).copied().unwrap_or(false)
                    });
                    if muxed && info.muxed_fields.insert(field.clone()) {
                        changed = true;
                    }
                }
                let contains = !info.muxed_fields.is_empty();
                if contains != info.contains_muxed {
                    info.contains_muxed = contains;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        let mut defs = Vec::new();
        for (file, aliases) in files.iter().zip(&file_aliases) {
            if is_test_file(&file.relative_path) {
                continue;
            }
            for item in &file.ast.items {
                match item {
                    Item::Fn(function) if !attr_is_cfg_test(&function.attrs) => {
                        defs.push(FunctionDef {
                            file,
                            name: function.sig.ident.to_string(),
                            owner: None,
                            aliases: aliases.clone(),
                            sig: &function.sig,
                            block: &function.block,
                        });
                    }
                    Item::Impl(item_impl) if !attr_is_cfg_test(&item_impl.attrs) => {
                        let owner = type_last_segment(&item_impl.self_ty, aliases);
                        for impl_item in &item_impl.items {
                            if let ImplItem::Fn(function) = impl_item {
                                if attr_is_cfg_test(&function.attrs) {
                                    continue;
                                }
                                defs.push(FunctionDef {
                                    file,
                                    name: function.sig.ident.to_string(),
                                    owner: owner.clone(),
                                    aliases: aliases.clone(),
                                    sig: &function.sig,
                                    block: &function.block,
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut analysis = ProjectAnalysis {
            macros,
            structs,
            functions: HashMap::new(),
        };

        let mut summaries: Vec<FnSummary> = defs.iter().map(signature_summary).collect();

        for _ in 0..8 {
            analysis.functions = build_function_map(&defs, &summaries);
            let mut computed = Vec::with_capacity(defs.len());
            for def in &defs {
                computed.push(compute_summary(def, &analysis));
            }
            let mut changed = false;
            for (old, new) in summaries.iter_mut().zip(computed) {
                if new.unconditional && !old.unconditional {
                    old.unconditional = true;
                    changed = true;
                }
                for index in new.depends_on {
                    if !old.depends_on.contains(&index) {
                        old.depends_on.push(index);
                        old.depends_on.sort_unstable();
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        analysis.functions = build_function_map(&defs, &summaries);
        analysis
    }
}

fn build_function_map(
    defs: &[FunctionDef<'_>],
    summaries: &[FnSummary],
) -> HashMap<String, Vec<FnSummary>> {
    let mut map: HashMap<String, Vec<FnSummary>> = HashMap::new();
    for (def, summary) in defs.iter().zip(summaries) {
        map.entry(def.name.clone())
            .or_default()
            .push(summary.clone());
    }
    map
}

fn signature_summary(def: &FunctionDef<'_>) -> FnSummary {
    let params = typed_params(def.sig);
    FnSummary {
        params: params.len(),
        owner: def.owner.clone(),
        return_type_name: return_type_name(def.sig, &def.aliases),
        unconditional: false,
        depends_on: Vec::new(),
    }
}

fn return_type_name(sig: &Signature, aliases: &HashMap<String, String>) -> Option<String> {
    match &sig.output {
        syn::ReturnType::Default => None,
        syn::ReturnType::Type(_, ty) => type_last_segment(ty, aliases),
    }
}

fn compute_summary(def: &FunctionDef<'_>, analysis: &ProjectAnalysis) -> FnSummary {
    let params = typed_params(def.sig);
    let mut summary = signature_summary(def);

    let baseline = run_probe(def, analysis, None);
    if baseline.contains || baseline.is_muxed {
        summary.unconditional = true;
    }

    for (index, (_, ty, _)) in params.iter().enumerate() {
        if !param_can_carry_muxed(ty, &def.aliases, &analysis.structs) {
            continue;
        }
        let value = run_probe(def, analysis, Some(index));
        if value.contains || value.is_muxed {
            summary.depends_on.push(index);
        }
    }
    summary
}

fn param_can_carry_muxed(
    ty: &Type,
    aliases: &HashMap<String, String>,
    structs: &HashMap<String, StructInfo>,
) -> bool {
    let Some(name) = type_last_segment(ty, aliases) else {
        return false;
    };
    if name == "MuxedAddress" || name == "Val" {
        return true;
    }
    structs.get(&name).is_some_and(|info| info.contains_muxed)
}

fn run_probe(
    def: &FunctionDef<'_>,
    analysis: &ProjectAnalysis,
    tainted_param: Option<usize>,
) -> Value {
    let mut engine = Engine::new_probe(def.file, analysis, def.aliases.clone(), def.owner.clone());
    engine.bind_params_probe(def.sig, tainted_param);
    engine.body_block = Some(def.block as *const _);
    engine.visit_block(def.block);
    union_values(&engine.returns)
}

fn union_values(values: &[Value]) -> Value {
    let mut out = Value::default();
    for value in values {
        out.contains |= value.contains;
        out.is_muxed |= value.is_muxed;
        if out.type_name.is_none() {
            out.type_name = value.type_name.clone();
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Macro expansion
// ---------------------------------------------------------------------------

fn split_top_level_commas(tokens: TokenStream) -> Vec<TokenStream> {
    let mut parts = Vec::new();
    let mut current = Vec::new();
    for tt in tokens {
        match &tt {
            TokenTree::Punct(punct) if punct.as_char() == ',' => {
                parts.push(current.drain(..).collect());
            }
            _ => current.push(tt),
        }
    }
    if !current.is_empty() {
        parts.push(current.into_iter().collect());
    }
    parts
}

fn parse_macro_def(tokens: &TokenStream) -> Option<MacroDef> {
    let trees: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let matcher = match trees.first() {
        Some(TokenTree::Group(group)) => group.stream(),
        _ => return None,
    };
    let mut body_group = None;
    for tree in trees.iter().skip(1) {
        match tree {
            TokenTree::Group(group) => {
                if body_group.is_some() {
                    // More than one arm.
                    return None;
                }
                body_group = Some(group.stream());
            }
            TokenTree::Punct(punct) if matches!(punct.as_char(), '=' | '>' | ';') => {}
            _ => return None,
        }
    }
    let body = body_group?;

    let mut params = Vec::new();
    let mut inner: Vec<TokenTree> = matcher.into_iter().collect();
    let mut index = 0;
    while index < inner.len() {
        match &inner[index] {
            TokenTree::Punct(punct) if punct.as_char() == '$' => {
                let name = match inner.get(index + 1) {
                    Some(TokenTree::Ident(ident)) => ident.to_string(),
                    _ => return None,
                };
                match (inner.get(index + 2), inner.get(index + 3)) {
                    (Some(TokenTree::Punct(colon)), Some(TokenTree::Ident(_)))
                        if colon.as_char() == ':' => {}
                    _ => return None,
                }
                params.push(name);
                index += 4;
            }
            TokenTree::Group(_) => return None,
            TokenTree::Punct(_) | TokenTree::Ident(_) | TokenTree::Literal(_) => index += 1,
        }
    }
    inner.clear();
    if body_has_unknown_dollar(&body, &params) {
        return None;
    }
    Some(MacroDef { params, body })
}

fn body_has_unknown_dollar(tokens: &TokenStream, params: &[String]) -> bool {
    let trees: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let mut index = 0;
    while index < trees.len() {
        match &trees[index] {
            TokenTree::Punct(punct) if punct.as_char() == '$' => {
                let Some(TokenTree::Ident(name)) = trees.get(index + 1) else {
                    return true;
                };
                if !params.contains(&name.to_string()) {
                    return true;
                }
                index += 2;
            }
            TokenTree::Group(group) => {
                if body_has_unknown_dollar(&group.stream(), params) {
                    return true;
                }
                index += 1;
            }
            _ => index += 1,
        }
    }
    false
}

fn substitute_macro_body(
    tokens: &TokenStream,
    values: &HashMap<String, TokenStream>,
) -> Option<TokenStream> {
    let trees: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let mut out: Vec<TokenTree> = Vec::new();
    let mut index = 0;
    while index < trees.len() {
        match &trees[index] {
            TokenTree::Punct(punct) if punct.as_char() == '$' => {
                let Some(TokenTree::Ident(name)) = trees.get(index + 1) else {
                    return None;
                };
                let replacement = values.get(&name.to_string())?;
                out.extend(replacement.clone());
                index += 2;
            }
            TokenTree::Group(group) => {
                let inner = substitute_macro_body(&group.stream(), values)?;
                let mut new_group = Group::new(group.delimiter(), inner);
                new_group.set_span(group.span());
                out.push(TokenTree::Group(new_group));
                index += 1;
            }
            other => {
                out.push(other.clone());
                index += 1;
            }
        }
    }
    Some(out.into_iter().collect())
}

enum Expanded {
    Expr(Expr),
    Block(syn::Block),
}

fn expand_macro_call(analysis: &ProjectAnalysis, mac: &syn::Macro) -> Option<Expanded> {
    let name = mac.path.segments.last()?.ident.to_string();
    if name == "vec" {
        let group = TokenTree::Group(Group::new(Delimiter::Bracket, mac.tokens.clone()));
        let stream: TokenStream = std::iter::once(group).collect();
        if let Ok(expr) = syn::parse2::<Expr>(stream) {
            return Some(Expanded::Expr(expr));
        }
        return None;
    }
    let defs = analysis.macros.get(&name)?;
    let args = split_top_level_commas(mac.tokens.clone());
    for def in defs {
        if def.params.len() != args.len() {
            continue;
        }
        let values: HashMap<String, TokenStream> = def
            .params
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        let Some(body) = substitute_macro_body(&def.body, &values) else {
            continue;
        };
        if let Ok(expr) = syn::parse2::<Expr>(body.clone()) {
            return Some(Expanded::Expr(expr));
        }
        let group = TokenTree::Group(Group::new(Delimiter::Brace, body));
        let stream: TokenStream = std::iter::once(group).collect();
        if let Ok(block) = syn::parse2::<syn::Block>(stream) {
            return Some(Expanded::Block(block));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Span text helpers
// ---------------------------------------------------------------------------

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

fn line_column_to_offset(
    text: &str,
    starts: &[usize],
    line: usize,
    column: usize,
) -> Option<usize> {
    if line == 0 || line > starts.len() {
        return None;
    }
    let start = starts[line - 1];
    let end = text[start..]
        .find('\n')
        .map(|offset| start + offset)
        .unwrap_or(text.len());
    let line_text = &text[start..end];
    let byte_in_line = line_text
        .char_indices()
        .nth(column)
        .map(|(offset, _)| offset)
        .unwrap_or(line_text.len());
    Some(start + byte_in_line)
}

/// Byte range of a span inside `text`, or `None` when the span points elsewhere.
pub fn span_byte_range(text: &str, span: Span) -> Option<(usize, usize)> {
    let starts = line_starts(text);
    let start = line_column_to_offset(text, &starts, span.start().line, span.start().column)?;
    let end = line_column_to_offset(text, &starts, span.end().line, span.end().column)?;
    if start > end
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        return None;
    }
    Some((start, end))
}

/// Source text covered by a span, when it is in this file.
pub fn span_text(text: &str, span: Span) -> Option<&str> {
    let (start, end) = span_byte_range(text, span)?;
    Some(&text[start..end])
}

// ---------------------------------------------------------------------------
// Flow engine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Bell001,
    Bell003,
    Probe,
}

#[derive(Debug, Clone, Default)]
struct Binding {
    contains: bool,
    is_muxed: bool,
    type_name: Option<String>,
    tainted_fields: Option<HashSet<String>>,
    fixable: bool,
    fix_sites: Vec<FixSite>,
    /// Local whose initializer holds `fix_sites`. Edits are safe only when
    /// every use of that local is a storage key.
    fix_guard: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct Value {
    contains: bool,
    is_muxed: bool,
    type_name: Option<String>,
    tainted_fields: Option<HashSet<String>>,
    fixable: bool,
    fix_sites: Vec<FixSite>,
    fix_guard: Option<String>,
    name: Option<String>,
}

struct Engine<'a> {
    file: &'a SourceFile,
    analysis: &'a ProjectAnalysis,
    aliases: HashMap<String, String>,
    owner: Option<String>,
    mode: Mode,
    bindings: HashMap<String, Binding>,
    handles: HashSet<String>,
    hits: Vec<FlowHit>,
    hit_guards: Vec<Option<String>>,
    identifier_uses: HashMap<String, usize>,
    returns: Vec<Value>,
    origin: Option<Span>,
    body_block: Option<*const syn::Block>,
    closure_depth: usize,
    expansion_depth: Cell<usize>,
}

impl<'a> Engine<'a> {
    fn new(
        file: &'a SourceFile,
        analysis: &'a ProjectAnalysis,
        aliases: HashMap<String, String>,
        mode: Mode,
        owner: Option<String>,
    ) -> Self {
        Engine {
            file,
            analysis,
            aliases,
            owner,
            mode,
            bindings: HashMap::new(),
            handles: HashSet::new(),
            hits: Vec::new(),
            hit_guards: Vec::new(),
            identifier_uses: HashMap::new(),
            returns: Vec::new(),
            origin: None,
            body_block: None,
            closure_depth: 0,
            expansion_depth: Cell::new(0),
        }
    }

    fn new_probe(
        file: &'a SourceFile,
        analysis: &'a ProjectAnalysis,
        aliases: HashMap<String, String>,
        owner: Option<String>,
    ) -> Self {
        Self::new(file, analysis, aliases, Mode::Probe, owner)
    }

    fn type_info(&self, ty: &Type) -> (Option<String>, bool, bool) {
        let name = type_last_segment(ty, &self.aliases);
        match name.as_deref() {
            Some("MuxedAddress") => (Some("MuxedAddress".to_string()), true, true),
            Some(other) => {
                let struct_muxed = self
                    .analysis
                    .structs
                    .get(other)
                    .is_some_and(|info| info.contains_muxed);
                (name, struct_muxed, false)
            }
            None => (None, false, false),
        }
    }

    fn bind_params(&mut self, signature: &Signature) {
        for (name, ty, _) in typed_params(signature) {
            let (type_name, contains, is_muxed) = self.type_info(ty);
            self.bindings.insert(
                name,
                Binding {
                    contains,
                    is_muxed,
                    type_name,
                    ..Binding::default()
                },
            );
        }
    }

    fn bind_params_probe(&mut self, signature: &Signature, tainted: Option<usize>) {
        for (index, (name, ty, _)) in typed_params(signature).into_iter().enumerate() {
            let (type_name, _, inherent_muxed_type) = self.type_info(ty);
            let active = tainted == Some(index);
            self.bindings.insert(
                name,
                Binding {
                    contains: active,
                    is_muxed: active && inherent_muxed_type,
                    type_name,
                    ..Binding::default()
                },
            );
        }
    }

    fn eval(&self, expr: &Expr) -> Value {
        self.eval_inner(expr, self.origin.is_none())
    }

    fn eval_inner(&self, expr: &Expr, allow_fix: bool) -> Value {
        match expr {
            Expr::Path(path) => {
                let Some(ident) = path.path.get_ident() else {
                    // Qualified path used as a constructor, for example `Key::new`.
                    return Value::default();
                };
                let name = ident.to_string();
                let Some(binding) = self.bindings.get(&name) else {
                    return Value::default();
                };
                if !binding.contains && !binding.is_muxed {
                    return Value {
                        type_name: binding.type_name.clone(),
                        ..Value::default()
                    };
                }
                let mut value = Value {
                    contains: binding.contains || binding.is_muxed,
                    is_muxed: binding.is_muxed,
                    type_name: binding.type_name.clone(),
                    tainted_fields: binding.tainted_fields.clone(),
                    fixable: binding.fixable,
                    fix_sites: binding.fix_sites.clone(),
                    fix_guard: binding.fix_guard.clone(),
                    name: Some(name),
                };
                if binding.is_muxed {
                    value.fix_sites.clear();
                    value.fixable = false;
                    value.fix_guard = None;
                    if allow_fix {
                        if let Some(text) = span_text(&self.file.text, path.span()) {
                            value.fixable = true;
                            value.fix_sites.push(FixSite {
                                span: path.span(),
                                replacement: format!("{text}.address()"),
                            });
                        }
                    }
                }
                value
            }
            Expr::Reference(reference) => self.eval_inner(&reference.expr, allow_fix),
            Expr::Paren(paren) => self.eval_inner(&paren.expr, allow_fix),
            Expr::Group(group) => self.eval_inner(&group.expr, allow_fix),
            Expr::Tuple(tuple) => {
                let parts: Vec<Value> = tuple
                    .elems
                    .iter()
                    .map(|elem| self.eval_inner(elem, allow_fix))
                    .collect();
                combine_parts(&parts, None, true)
            }
            Expr::Array(array) => {
                let parts: Vec<Value> = array
                    .elems
                    .iter()
                    .map(|elem| self.eval_inner(elem, allow_fix))
                    .collect();
                combine_parts(&parts, None, true)
            }
            Expr::Struct(structure) => {
                let type_name = structure
                    .path
                    .segments
                    .last()
                    .map(|segment| segment.ident.to_string());
                let mut parts = Vec::new();
                let mut tainted_fields = HashSet::new();
                for field in &structure.fields {
                    let value = self.eval_inner(&field.expr, allow_fix);
                    if value.contains || value.is_muxed {
                        let field_name = match &field.member {
                            syn::Member::Named(ident) => ident.to_string(),
                            syn::Member::Unnamed(index) => index.index.to_string(),
                        };
                        tainted_fields.insert(field_name);
                    }
                    parts.push(value);
                }
                let rest_value = structure
                    .rest
                    .as_ref()
                    .map(|rest| self.eval_inner(rest, allow_fix));
                let rest_tainted = rest_value
                    .as_ref()
                    .is_some_and(|value| value.contains || value.is_muxed);
                let mut out = combine_parts(&parts, type_name, false);
                out.fixable = false;
                out.fix_sites.clear();
                out.fix_guard = None;
                if let Some(rest) = rest_value {
                    if rest.contains || rest.is_muxed {
                        out.contains = true;
                        if out.name.is_none() {
                            out.name = rest.name;
                        }
                        out.tainted_fields = None;
                    }
                }
                if out.contains {
                    out.tainted_fields = if rest_tainted {
                        None
                    } else {
                        Some(tainted_fields)
                    };
                }
                out
            }
            Expr::Field(field) => {
                let base = self.eval_inner(&field.base, allow_fix);
                let field_name = match &field.member {
                    syn::Member::Named(ident) => ident.to_string(),
                    syn::Member::Unnamed(index) => index.index.to_string(),
                };
                let mut out = Value::default();
                if let Some(type_name) = &base.type_name {
                    if let Some(info) = self.analysis.structs.get(type_name) {
                        if info.muxed_fields.contains(&field_name) {
                            out.contains = true;
                            out.is_muxed = true;
                            out.type_name = info.field_types.get(&field_name).cloned().flatten();
                            out.name = span_text(&self.file.text, field.span())
                                .map(ToString::to_string)
                                .or_else(|| base.name.clone());
                            if allow_fix {
                                if let Some(text) = span_text(&self.file.text, field.span()) {
                                    out.fixable = true;
                                    out.fix_sites.push(FixSite {
                                        span: field.span(),
                                        replacement: format!("{text}.address()"),
                                    });
                                }
                            }
                            return out;
                        }
                        if info.field_types.contains_key(&field_name) {
                            // The struct declares this field with a non-muxed type.
                            out.type_name = info.field_types.get(&field_name).cloned().flatten();
                            return out;
                        }
                    }
                }
                if base.contains || base.is_muxed {
                    match &base.tainted_fields {
                        Some(fields) if fields.contains(&field_name) => {
                            out.contains = true;
                            out.type_name = base
                                .type_name
                                .as_ref()
                                .and_then(|name| self.analysis.structs.get(name))
                                .and_then(|info| info.field_types.get(&field_name))
                                .cloned()
                                .flatten();
                            if out.type_name.as_deref() == Some("MuxedAddress") {
                                out.is_muxed = true;
                            }
                            out.name = span_text(&self.file.text, field.span())
                                .map(ToString::to_string)
                                .or_else(|| base.name.clone());
                        }
                        Some(_) => {}
                        None => {
                            // Unknown composite: the field may be the muxed part.
                            out.contains = true;
                            out.name = base.name.clone();
                        }
                    }
                }
                out
            }
            Expr::MethodCall(call) => {
                let method = call.method.to_string();
                match method.as_str() {
                    "address" => Value {
                        type_name: Some("Address".to_string()),
                        ..Value::default()
                    },
                    "id" => Value {
                        type_name: Some("u64".to_string()),
                        ..Value::default()
                    },
                    "clone" | "to_val" | "as_val" => {
                        let mut value = self.eval_inner(&call.receiver, allow_fix);
                        if method != "clone" {
                            value.is_muxed = false;
                        }
                        value
                    }
                    _ => {
                        let receiver = self.eval_inner(&call.receiver, allow_fix);
                        let args: Vec<Value> = call
                            .args
                            .iter()
                            .map(|arg| self.eval_inner(arg, allow_fix))
                            .collect();
                        self.call_value(
                            &method,
                            &args,
                            LookupKind::Method(receiver.type_name.as_deref()),
                        )
                    }
                }
            }
            Expr::Call(call) => {
                let args: Vec<Value> = call
                    .args
                    .iter()
                    .map(|arg| self.eval_inner(arg, allow_fix))
                    .collect();
                let segments: Vec<String> = match &*call.func {
                    Expr::Path(path) => path
                        .path
                        .segments
                        .iter()
                        .map(|segment| segment.ident.to_string())
                        .collect(),
                    _ => Vec::new(),
                };
                let Some((name, qualifier)) = segments.split_last() else {
                    return Value::default();
                };
                let is_upper = name.chars().next().is_some_and(char::is_uppercase);
                if is_upper {
                    let mut out = combine_parts(&args, Some(name.clone()), false);
                    out.fixable = false;
                    out.fix_sites.clear();
                    out.fix_guard = None;
                    // A tuple-struct constructor is not a muxed value unless its
                    // field type says so; it only contains one.
                    out.is_muxed = false;
                    return out;
                }
                let kind = match qualifier.last() {
                    None => LookupKind::Free,
                    Some(first) => {
                        let raw = if first == "Self" {
                            self.owner.as_deref().unwrap_or(first.as_str())
                        } else {
                            first.as_str()
                        };
                        let owner = self.aliases.get(raw).map(String::as_str).unwrap_or(raw);
                        LookupKind::Associated(owner)
                    }
                };
                self.call_value(name, &args, kind)
            }
            Expr::Macro(expr_macro) => {
                if self.expansion_depth.get() >= 4 {
                    return Value::default();
                }
                match expand_macro_call(self.analysis, &expr_macro.mac) {
                    Some(Expanded::Expr(expanded)) => {
                        self.expansion_depth.set(self.expansion_depth.get() + 1);
                        let value = self.eval_inner(&expanded, false);
                        self.expansion_depth.set(self.expansion_depth.get() - 1);
                        value
                    }
                    Some(Expanded::Block(block)) => {
                        self.expansion_depth.set(self.expansion_depth.get() + 1);
                        let value = self.eval_block_value(&block);
                        self.expansion_depth.set(self.expansion_depth.get() - 1);
                        value
                    }
                    None => Value::default(),
                }
            }
            Expr::Unary(unary) => self.eval_inner(&unary.expr, allow_fix),
            Expr::Cast(cast) => {
                let mut value = self.eval_inner(&cast.expr, false);
                value.is_muxed = false;
                value.fixable = false;
                value.fix_sites.clear();
                value.fix_guard = None;
                value
            }
            Expr::If(if_expr) => {
                let then_value = self.eval_block_value(&if_expr.then_branch);
                let else_value = if_expr
                    .else_branch
                    .as_ref()
                    .map(|(_, else_expr)| self.eval_inner(else_expr, allow_fix))
                    .unwrap_or_default();
                combine_parts(&[then_value, else_value], None, true)
            }
            Expr::Match(match_expr) => {
                let parts: Vec<Value> = match_expr
                    .arms
                    .iter()
                    .map(|arm| self.eval_inner(&arm.body, allow_fix))
                    .collect();
                combine_parts(&parts, None, true)
            }
            Expr::Block(block_expr) => self.eval_block_value(&block_expr.block),
            Expr::Return(ret) => ret
                .expr
                .as_ref()
                .map(|expr| self.eval_inner(expr, allow_fix))
                .unwrap_or_default(),
            _ => Value::default(),
        }
    }

    fn eval_block_value(&self, block: &syn::Block) -> Value {
        let mut child = Engine::new_probe(
            self.file,
            self.analysis,
            self.aliases.clone(),
            self.owner.clone(),
        );
        child.bindings = self.bindings.clone();
        child.handles = self.handles.clone();
        child.origin = self.origin;
        child.body_block = Some(block as *const _);
        child.visit_block(block);
        union_values(&child.returns)
    }

    fn call_value(&self, name: &str, args: &[Value], kind: LookupKind<'_>) -> Value {
        let Some(summaries) = self.analysis.functions.get(name) else {
            return Value::default();
        };
        let mut out = Value::default();
        let mut matched = false;
        for pass in 0..2 {
            for summary in summaries {
                if summary.params != args.len() {
                    continue;
                }
                let owner_ok = match kind {
                    LookupKind::Free => summary.owner.is_none(),
                    LookupKind::Associated(owner) => summary.owner.as_deref() == Some(owner),
                    LookupKind::Method(Some(owner)) => {
                        summary.owner.as_deref() == Some(owner)
                            || (pass == 1 && summary.owner.is_some())
                    }
                    LookupKind::Method(None) => summary.owner.is_some(),
                };
                if !owner_ok {
                    continue;
                }
                if pass == 1
                    && matches!(kind, LookupKind::Method(Some(owner)) if summary.owner.as_deref() == Some(owner))
                {
                    continue;
                }
                matched = true;
                if out.type_name.is_none() {
                    out.type_name = summary.return_type_name.clone();
                }
                if summary.return_type_name.as_deref() == Some("MuxedAddress") {
                    out.contains = true;
                    out.is_muxed = true;
                }
                if summary.unconditional {
                    out.contains = true;
                }
                for &index in &summary.depends_on {
                    if args
                        .get(index)
                        .is_some_and(|arg| arg.contains || arg.is_muxed)
                    {
                        out.contains = true;
                    }
                }
            }
            if matched || !matches!(kind, LookupKind::Method(Some(_))) {
                break;
            }
        }
        if out.contains && !out.is_muxed {
            out.tainted_fields = None;
        }
        out.name = Some(name.to_string());
        out.fixable = false;
        out.fix_sites.clear();
        out.fix_guard = None;
        out
    }

    fn record_return(&mut self, value: Value) {
        if self.mode == Mode::Probe {
            self.returns.push(value);
        }
    }

    fn push_hit(&mut self, span: Span, name: String, fixes: Vec<FixSite>, guard: Option<String>) {
        let (span, fixes, guard) = match self.origin {
            Some(origin) => (origin, Vec::new(), None),
            None => (span, fixes, guard),
        };
        self.hits.push(FlowHit { span, name, fixes });
        self.hit_guards.push(guard);
    }

    fn bind_pattern(&mut self, pat: &Pat, declared: Option<&Type>, value: Value) {
        match pat {
            Pat::Type(pat_type) => self.bind_pattern(&pat_type.pat, Some(&pat_type.ty), value),
            Pat::Paren(paren) => self.bind_pattern(&paren.pat, declared, value),
            Pat::Reference(reference) => self.bind_pattern(&reference.pat, declared, value),
            Pat::Ident(ident) => {
                if let Some((_, subpat)) = &ident.subpat {
                    self.bind_pattern(subpat, declared, value);
                    return;
                }
                self.bind_ident(ident.ident.to_string(), declared, value);
            }
            other => {
                let declared_contains = declared.map(|ty| self.type_info(ty).1).unwrap_or(false);
                let contains = declared_contains || value.contains || value.is_muxed;
                for name in pattern_names(other) {
                    self.insert_plain_binding(name, contains);
                }
            }
        }
    }

    fn insert_plain_binding(&mut self, name: String, contains: bool) {
        self.handles.remove(&name);
        self.bindings.insert(
            name,
            Binding {
                contains,
                ..Binding::default()
            },
        );
    }

    fn bind_ident(&mut self, name: String, declared: Option<&Type>, value: Value) {
        let (declared_type, declared_contains, declared_muxed) = match declared {
            Some(ty) => self.type_info(ty),
            None => (None, false, false),
        };
        let is_muxed = declared_muxed || value.is_muxed;
        let contains = is_muxed || declared_contains || value.contains;
        // Initializer edits are safe only for an untyped local whose sites are
        // fresh (not copied from another local).
        let keep_init_fix =
            !is_muxed && declared.is_none() && value.fix_guard.is_none() && value.fixable;
        self.handles.remove(&name);
        self.bindings.insert(
            name.clone(),
            Binding {
                contains,
                is_muxed,
                type_name: declared_type.or(value.type_name),
                tainted_fields: if is_muxed { None } else { value.tainted_fields },
                fixable: keep_init_fix,
                fix_sites: if keep_init_fix {
                    value.fix_sites
                } else {
                    Vec::new()
                },
                fix_guard: if keep_init_fix { Some(name) } else { None },
            },
        );
    }

    fn finalize_hit_guards(&mut self) {
        let mut guard_hits: HashMap<&str, usize> = HashMap::new();
        for name in self.hit_guards.iter().flatten() {
            *guard_hits.entry(name.as_str()).or_insert(0) += 1;
        }
        for (hit, guard) in self.hits.iter_mut().zip(&self.hit_guards) {
            if let Some(name) = guard {
                let uses = self.identifier_uses.get(name).copied().unwrap_or(0);
                if uses != guard_hits.get(name.as_str()).copied().unwrap_or(0) {
                    hit.fixes.clear();
                }
            }
        }
    }
}

fn combine_parts(parts: &[Value], type_name: Option<String>, keep_fix: bool) -> Value {
    let mut out = Value {
        type_name,
        ..Value::default()
    };
    let mut any = false;
    let mut all_fixable = true;
    let mut guard: Option<String> = None;
    let mut guard_conflict = false;
    for part in parts {
        if part.contains || part.is_muxed {
            any = true;
            if out.name.is_none() {
                out.name = part.name.clone();
            }
            if keep_fix && part.fixable {
                out.fix_sites.extend(part.fix_sites.clone());
                if let Some(part_guard) = &part.fix_guard {
                    match &guard {
                        None => guard = Some(part_guard.clone()),
                        Some(existing) if existing != part_guard => guard_conflict = true,
                        Some(_) => {}
                    }
                }
            } else {
                all_fixable = false;
            }
        }
    }
    out.contains = any;
    out.is_muxed = false;
    out.fixable = any && keep_fix && all_fixable && !guard_conflict && !out.fix_sites.is_empty();
    if out.fixable {
        out.fix_guard = guard;
    } else {
        out.fix_sites.clear();
        out.fix_guard = None;
    }
    out
}

fn pattern_names(pat: &Pat) -> Vec<String> {
    let mut names = Vec::new();
    collect_names(pat, &mut names);
    names
}

fn collect_names(pat: &Pat, out: &mut Vec<String>) {
    match pat {
        Pat::Ident(ident) => {
            out.push(ident.ident.to_string());
            if let Some((_, subpat)) = &ident.subpat {
                collect_names(subpat, out);
            }
        }
        Pat::Type(pat_type) => collect_names(&pat_type.pat, out),
        Pat::Paren(paren) => collect_names(&paren.pat, out),
        Pat::Reference(reference) => collect_names(&reference.pat, out),
        Pat::Slice(slice) => slice.elems.iter().for_each(|elem| collect_names(elem, out)),
        Pat::Tuple(tuple) => tuple.elems.iter().for_each(|elem| collect_names(elem, out)),
        Pat::Struct(structure) => structure
            .fields
            .iter()
            .for_each(|field| collect_names(&field.pat, out)),
        _ => {}
    }
}

fn storage_key<'a>(call: &'a syn::ExprMethodCall, handles: &HashSet<String>) -> Option<&'a Expr> {
    const STORAGE_METHODS: [&str; 5] = ["get", "set", "has", "remove", "extend_ttl"];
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
    const STORAGE_TIERS: [&str; 3] = ["persistent", "instance", "temporary"];
    let Expr::MethodCall(tier) = expr else {
        return false;
    };
    tier.args.is_empty()
        && STORAGE_TIERS.contains(&tier.method.to_string().as_str())
        && matches!(tier.receiver.as_ref(), Expr::MethodCall(call) if call.method == "storage" && call.args.is_empty())
}

fn is_events_publish(call: &syn::ExprMethodCall) -> bool {
    call.method == "publish"
        && matches!(
            &*call.receiver,
            Expr::MethodCall(inner) if inner.method == "events" && inner.args.is_empty()
        )
}

fn is_direct_id_call(expr: &Expr) -> bool {
    match expr {
        Expr::MethodCall(call) => call.method == "id" && call.args.is_empty(),
        Expr::Paren(paren) => is_direct_id_call(&paren.expr),
        Expr::Group(group) => is_direct_id_call(&group.expr),
        _ => false,
    }
}

impl<'ast> Visit<'ast> for Engine<'_> {
    fn visit_block(&mut self, block: &'ast syn::Block) {
        let is_body = self
            .body_block
            .is_some_and(|pointer| std::ptr::eq(pointer, block as *const _));
        let saved_bindings = self.bindings.clone();
        let saved_handles = self.handles.clone();
        let len = block.stmts.len();
        for (index, stmt) in block.stmts.iter().enumerate() {
            if is_body && index + 1 == len {
                if let Stmt::Expr(expr, None) = stmt {
                    let value = self.eval(expr);
                    self.record_return(value);
                }
            }
            self.visit_stmt(stmt);
        }
        self.bindings = saved_bindings;
        self.handles = saved_handles;
    }

    fn visit_local(&mut self, local: &'ast Local) {
        let init_value = local
            .init
            .as_ref()
            .map(|init| self.eval(&init.expr))
            .unwrap_or_default();
        visit::visit_local(self, local);
        let declared = match &local.pat {
            Pat::Type(pat_type) => Some(&*pat_type.ty),
            _ => None,
        };
        // Position-aware destructuring for `let (a, b) = (x, y);`.
        if let (Pat::Tuple(pat), Some(init)) = (&local.pat, &local.init) {
            if let Expr::Tuple(tuple) = &*init.expr {
                if pat.elems.len() == tuple.elems.len() {
                    for (pat_elem, expr_elem) in pat.elems.iter().zip(&tuple.elems) {
                        let value = self.eval(expr_elem);
                        self.bind_pattern(pat_elem, None, value);
                    }
                    return;
                }
            }
        }
        if let (Pat::Type(pat_type), Some(init)) = (&local.pat, &local.init) {
            if let (Pat::Tuple(pat), Expr::Tuple(tuple)) = (&*pat_type.pat, &*init.expr) {
                if pat.elems.len() == tuple.elems.len() {
                    let elem_types: Option<&syn::punctuated::Punctuated<Type, syn::Token![,]>> =
                        match &*pat_type.ty {
                            Type::Tuple(type_tuple)
                                if type_tuple.elems.len() == pat.elems.len() =>
                            {
                                Some(&type_tuple.elems)
                            }
                            _ => None,
                        };
                    for (index, (pat_elem, expr_elem)) in
                        pat.elems.iter().zip(&tuple.elems).enumerate()
                    {
                        let value = self.eval(expr_elem);
                        let ty = elem_types.and_then(|types| types.iter().nth(index));
                        self.bind_pattern(pat_elem, ty, value);
                    }
                    return;
                }
            }
        }
        self.bind_pattern(&local.pat, declared, init_value);

        if let Pat::Ident(binding) = &local.pat {
            let immutable = binding.mutability.is_none() && binding.subpat.is_none();
            if immutable
                && local
                    .init
                    .as_ref()
                    .is_some_and(|init| is_storage_tier(&init.expr))
            {
                self.handles.insert(binding.ident.to_string());
            }
        }
    }

    fn visit_expr_assign(&mut self, assign: &'ast syn::ExprAssign) {
        let value = self.eval(&assign.right);
        visit::visit_expr_assign(self, assign);
        if let Expr::Path(path) = &*assign.left {
            if let Some(ident) = path.path.get_ident() {
                let name = ident.to_string();
                if !self.handles.contains(&name) {
                    self.bind_ident(name, None, value);
                }
            }
        }
    }

    fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
        if let Some(ident) = path.path.get_ident() {
            *self.identifier_uses.entry(ident.to_string()).or_insert(0) += 1;
        }
        visit::visit_expr_path(self, path);
    }

    fn visit_item(&mut self, _item: &'ast Item) {
        // Nested items do not share the outer function's bindings or return.
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        self.closure_depth += 1;
        visit::visit_expr_closure(self, closure);
        self.closure_depth -= 1;
    }

    fn visit_expr_return(&mut self, ret: &'ast syn::ExprReturn) {
        if self.mode == Mode::Probe && self.closure_depth == 0 {
            let value = ret
                .expr
                .as_ref()
                .map(|expr| self.eval(expr))
                .unwrap_or_default();
            self.record_return(value);
        }
        visit::visit_expr_return(self, ret);
    }

    fn visit_expr_struct(&mut self, expr: &'ast syn::ExprStruct) {
        if self.mode == Mode::Bell003 {
            for field in &expr.fields {
                if !is_direct_id_call(&field.expr) {
                    self.visit_expr(&field.expr);
                }
            }
            if let Some(rest) = &expr.rest {
                self.visit_expr(rest);
            }
        } else {
            visit::visit_expr_struct(self, expr);
        }
    }

    fn visit_expr_macro(&mut self, expr_macro: &'ast ExprMacro) {
        if self.expansion_depth.get() >= 4 {
            return;
        }
        match expand_macro_call(self.analysis, &expr_macro.mac) {
            Some(Expanded::Expr(expanded)) => {
                self.expansion_depth.set(self.expansion_depth.get() + 1);
                let saved_origin = self.origin;
                if self.origin.is_none() {
                    self.origin = Some(expr_macro.span());
                }
                self.visit_expr(&expanded);
                self.origin = saved_origin;
                self.expansion_depth.set(self.expansion_depth.get() - 1);
            }
            Some(Expanded::Block(block)) => {
                self.expansion_depth.set(self.expansion_depth.get() + 1);
                let saved_origin = self.origin;
                if self.origin.is_none() {
                    self.origin = Some(expr_macro.span());
                }
                self.visit_block(&block);
                self.origin = saved_origin;
                self.expansion_depth.set(self.expansion_depth.get() - 1);
            }
            None => visit::visit_expr_macro(self, expr_macro),
        }
    }

    fn visit_stmt_macro(&mut self, stmt_macro: &'ast StmtMacro) {
        if self.expansion_depth.get() >= 4 {
            return;
        }
        match expand_macro_call(self.analysis, &stmt_macro.mac) {
            Some(Expanded::Expr(expanded)) => {
                self.expansion_depth.set(self.expansion_depth.get() + 1);
                let saved_origin = self.origin;
                if self.origin.is_none() {
                    self.origin = Some(stmt_macro.span());
                }
                self.visit_expr(&expanded);
                self.origin = saved_origin;
                self.expansion_depth.set(self.expansion_depth.get() - 1);
            }
            Some(Expanded::Block(block)) => {
                self.expansion_depth.set(self.expansion_depth.get() + 1);
                let saved_origin = self.origin;
                if self.origin.is_none() {
                    self.origin = Some(stmt_macro.span());
                }
                self.visit_block(&block);
                self.origin = saved_origin;
                self.expansion_depth.set(self.expansion_depth.get() - 1);
            }
            None => visit::visit_stmt_macro(self, stmt_macro),
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if self.mode == Mode::Bell001 {
            if let Some(key) = storage_key(call, &self.handles) {
                let value = self.eval(key);
                if value.contains || value.is_muxed {
                    let name = value
                        .name
                        .clone()
                        .or_else(|| span_text(&self.file.text, key.span()).map(ToString::to_string))
                        .unwrap_or_else(|| "key".to_string());
                    let fixes = if value.fixable {
                        value.fix_sites.clone()
                    } else {
                        Vec::new()
                    };
                    let guard = value.fix_guard.clone();
                    self.push_hit(key.span(), name, fixes, guard);
                }
            }
        }
        if self.mode == Mode::Bell003 && call.method == "id" && call.args.is_empty() {
            let receiver = self.eval(&call.receiver);
            if receiver.is_muxed {
                let name = receiver
                    .name
                    .clone()
                    .or_else(|| {
                        span_text(&self.file.text, call.receiver.span()).map(ToString::to_string)
                    })
                    .unwrap_or_else(|| "value".to_string());
                let mut fixes = Vec::new();
                if self.origin.is_none() {
                    if let Some(text) = span_text(&self.file.text, call.receiver.span()) {
                        fixes.push(FixSite {
                            span: call.span(),
                            replacement: format!("{text}.address()"),
                        });
                    }
                }
                self.push_hit(call.span(), name, fixes, None);
            }
        }
        if self.mode == Mode::Bell003 && is_events_publish(call) {
            // `env.events().publish(topics, data)` is the intended place for an id.
            return;
        }
        visit::visit_expr_method_call(self, call);
    }
}

type FileFunction<'a> = (&'a Signature, &'a syn::Block, Option<String>);

fn function_items(file: &SourceFile) -> Vec<FileFunction<'_>> {
    let aliases = type_aliases(&file.ast);
    let mut functions = Vec::new();
    for item in &file.ast.items {
        match item {
            Item::Fn(function) => {
                functions.push((&function.sig, function.block.as_ref(), None));
            }
            Item::Impl(item_impl) => {
                let owner = type_last_segment(&item_impl.self_ty, &aliases);
                for impl_item in &item_impl.items {
                    if let ImplItem::Fn(function) = impl_item {
                        functions.push((&function.sig, &function.block, owner.clone()));
                    }
                }
            }
            _ => {}
        }
    }
    functions
}

fn bell003_functions(file: &SourceFile) -> Vec<FileFunction<'_>> {
    let aliases = type_aliases(&file.ast);
    let mut functions = Vec::new();
    for item in &file.ast.items {
        match item {
            Item::Fn(function) => {
                if !attr_is_cfg_test(&function.attrs) {
                    functions.push((&function.sig, function.block.as_ref(), None));
                }
            }
            Item::Impl(item_impl) => {
                if attr_is_cfg_test(&item_impl.attrs) {
                    continue;
                }
                let owner = type_last_segment(&item_impl.self_ty, &aliases);
                for impl_item in &item_impl.items {
                    if let ImplItem::Fn(function) = impl_item {
                        if !attr_is_cfg_test(&function.attrs) {
                            functions.push((&function.sig, &function.block, owner.clone()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    functions
}

/// Run the flow engine for BELL001 on one file.
pub fn bell001_hits(file: &SourceFile, analysis: &ProjectAnalysis) -> Vec<FlowHit> {
    let aliases = type_aliases(&file.ast);
    let mut hits = Vec::new();
    for (sig, block, owner) in function_items(file) {
        let mut engine = Engine::new(file, analysis, aliases.clone(), Mode::Bell001, owner);
        engine.bind_params(sig);
        engine.visit_block(block);
        engine.finalize_hit_guards();
        hits.extend(engine.hits);
    }
    hits
}

/// Run the flow engine for BELL003 on one file.
pub fn bell003_hits(file: &SourceFile, analysis: &ProjectAnalysis) -> Vec<FlowHit> {
    if is_test_file(&file.relative_path) {
        return Vec::new();
    }
    let aliases = type_aliases(&file.ast);
    let mut hits = Vec::new();
    for (sig, block, owner) in bell003_functions(file) {
        let mut engine = Engine::new(file, analysis, aliases.clone(), Mode::Bell003, owner);
        engine.bind_params(sig);
        engine.visit_block(block);
        hits.extend(engine.hits);
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syn_util::source_file_for_test;

    fn analysis_for(files: &[&SourceFile]) -> ProjectAnalysis {
        ProjectAnalysis::from_files(files)
    }

    fn hits_for(source: &str) -> Vec<FlowHit> {
        let file = source_file_for_test(source);
        let analysis = analysis_for(&[&file]);
        bell001_hits(&file, &analysis)
    }

    fn id_hits_for(source: &str) -> Vec<FlowHit> {
        let file = source_file_for_test(source);
        let analysis = analysis_for(&[&file]);
        bell003_hits(&file, &analysis)
    }

    #[test]
    fn expands_a_simple_local_macro_in_a_key() {
        let hits = hits_for(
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
        assert_eq!(hits.len(), 1);
        assert!(hits[0].name.contains("key"));
    }

    #[test]
    fn expands_a_statement_macro_that_calls_storage_set() {
        let hits = hits_for(
            r#"
macro_rules! store {
    ($env:expr, $key:expr, $value:expr) => { $env.storage().persistent().set($key, $value) };
}

pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    store!(env, &to, &amount);
}
"#,
        );
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn same_method_name_on_another_type_does_not_taint() {
        let hits = hits_for(
            r#"
struct Label;
impl Label {
    fn from_str(env: &Env, text: &str) -> Label { Label }
}
impl MuxedAddress {
    fn from_str(env: &Env, text: &str) -> MuxedAddress { todo!() }
}
fn label(env: &Env) -> Label {
    Label::from_str(env, "ethereum")
}
pub fn deposit(env: Env) {
    let key = label(&env);
    env.storage().persistent().set(&key, &1);
}
"#,
        );
        assert!(hits.is_empty());
    }

    #[test]
    fn muxed_from_str_still_taints_the_key() {
        let hits = hits_for(
            r#"
impl MuxedAddress {
    fn from_str(env: &Env, text: &str) -> MuxedAddress { todo!() }
}
pub fn deposit(env: Env) {
    let key = MuxedAddress::from_str(&env, "M...");
    env.storage().persistent().set(&key, &1);
}
"#,
        );
        assert_eq!(hits.len(), 1);
        assert!(hits[0].name.contains("key"));
    }

    #[test]
    fn method_lookup_uses_the_receiver_type() {
        let hits = hits_for(
            r#"
struct Label;
impl Label {
    fn new() -> Label { Label }
}
struct World;
impl World {
    fn new() -> World { World }
    fn chain(&self) -> Label { Label::new() }
}
struct Other;
impl Other {
    fn chain(&self) -> MuxedAddress { todo!() }
}
pub fn deposit(env: Env) {
    let w = World::new();
    let key = w.chain();
    env.storage().persistent().set(&key, &1);
}
"#,
        );
        assert!(hits.is_empty());
    }

    #[test]
    fn follows_a_helper_function_return_value() {
        let hits = hits_for(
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
        assert_eq!(hits.len(), 1);
        assert!(hits[0].name.contains("key"));
    }

    #[test]
    fn follows_a_struct_field_through_a_typed_parameter() {
        let hits = hits_for(
            r#"
struct Key {
    owner: MuxedAddress,
    tag: u32,
}

fn store_key(env: &Env, key: &Key) {
    env.storage().persistent().set(&key.owner, &1);
}

fn store_tag(env: &Env, key: &Key) {
    env.storage().persistent().set(&key.tag, &1);
}
"#,
        );
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn follows_a_muxed_value_from_another_file() {
        let helper = source_file_for_test(
            r#"
pub fn pass_through(to: MuxedAddress) -> MuxedAddress {
    to.clone()
}
"#,
        );
        let caller = source_file_for_test(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let moved = pass_through(to);
    env.storage().persistent().set(&moved, &amount);
}
"#,
        );
        let mut helper = helper;
        helper.relative_path = std::path::PathBuf::from("src/helper.rs");
        let analysis = analysis_for(&[&helper, &caller]);
        let hits = bell001_hits(&caller, &analysis);
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn unsupported_macro_is_left_alone() {
        let hits = hits_for(
            r#"
macro_rules! repeat_key {
    ($($x:expr),*) => { ($($x),*) };
}

pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key = repeat_key!(to);
    env.storage().persistent().set(&key, &amount);
}
"#,
        );
        assert!(hits.is_empty());
    }

    #[test]
    fn follows_id_on_a_helper_result_and_struct_field() {
        let hits = id_hits_for(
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
        assert_eq!(hits.len(), 2);
    }

    #[test]
    fn records_fixes_for_a_direct_muxed_key() {
        let hits = hits_for(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    env.storage().persistent().set(&to, &amount);
}
"#,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].fixes.len(), 1);
        assert_eq!(hits[0].fixes[0].replacement, "to.address()");
    }

    #[test]
    fn does_not_leak_a_closure_return_into_a_helper_summary() {
        let hits = hits_for(
            r#"
fn helper(to: MuxedAddress) -> Option<MuxedAddress> {
    let _f = || { return Some(to); };
    None
}

pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key = helper(to);
    env.storage().persistent().set(&key, &amount);
}
"#,
        );
        assert!(hits.is_empty());
    }

    #[test]
    fn skips_composite_fix_when_the_key_local_has_other_uses() {
        let hits = hits_for(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key = (symbol_short!("dep"), to);
    log(key.clone());
    env.storage().persistent().set(&key, &amount);
}
"#,
        );
        assert_eq!(hits.len(), 1);
        assert!(hits[0].fixes.is_empty());
    }

    #[test]
    fn skips_composite_fix_for_a_typed_key_local() {
        let hits = hits_for(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key: (Symbol, MuxedAddress) = (symbol_short!("dep"), to);
    env.storage().persistent().set(&key, &amount);
}
"#,
        );
        assert_eq!(hits.len(), 1);
        assert!(hits[0].fixes.is_empty());
    }

    #[test]
    fn fixes_composite_key_when_the_local_is_only_a_key() {
        let hits = hits_for(
            r#"
pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key = (symbol_short!("dep"), to);
    env.storage().persistent().set(&key, &amount);
}
"#,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].fixes.len(), 1);
    }

    #[test]
    fn typed_tuple_destructuring_keeps_element_types() {
        let hits = id_hits_for(
            r#"
pub fn deposit(env: Env, to: MuxedAddress) {
    let (owner, count): (MuxedAddress, u32) = (to, 1);
    let id = owner.id();
}
"#,
        );
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn macro_expanded_key_has_no_safe_edit() {
        let hits = hits_for(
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
        assert_eq!(hits.len(), 1);
        assert!(hits[0].fixes.is_empty());
    }
}
