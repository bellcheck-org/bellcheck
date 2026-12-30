//! Automatic fixes.
//!
//! `--fix` applies only high-confidence, safe edits: BELL001 storage keys are
//! changed to use `.address()`. Review-prompt fixes for BELL002 and BELL003
//! are opt-in through `--fix-review`, because those findings ask for a human
//! decision. Every edit is a plain text splice at a source span; files that
//! cannot be mapped are left alone.

use std::fs;

use syn::visit::{self, Visit};
use syn::Expr;

use crate::config::is_suppressed_at;
use crate::flow::{self, ProjectAnalysis};
use crate::project::{display_relative, Project, SourceFile};
use crate::rules::bell002_plain_address_destination::flagged_params;
use crate::syn_util::is_test_file;
use crate::Error;

/// Options for automatic fixes.
#[derive(Debug, Clone, Copy, Default)]
pub struct FixOptions {
    /// Also apply opt-in fixes for review prompts (BELL002 and BELL003).
    pub review: bool,
    /// Plan edits and report them, but do not write files.
    pub dry_run: bool,
}

/// One edit applied to a source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixEdit {
    /// File path relative to the scanned root.
    pub file: String,
    /// 1-based line where the edit starts.
    pub line: u32,
    /// Rule that proposed the edit.
    pub rule_id: String,
    /// Text before the edit.
    pub old: String,
    /// Text after the edit.
    pub new: String,
}

/// What a fix run changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FixReport {
    /// Edits, in file and source order.
    pub edits: Vec<FixEdit>,
    /// Number of files whose contents changed.
    pub files_changed: usize,
    /// True when the run only planned edits.
    pub dry_run: bool,
}

impl FixReport {
    /// One-line report note, or `None` when there is nothing to say.
    pub fn note(&self) -> Option<String> {
        if self.edits.is_empty() {
            return None;
        }
        let verb = if self.dry_run {
            "Would apply"
        } else {
            "Applied"
        };
        Some(format!(
            "{verb} {} fix(es) in {} file(s).",
            self.edits.len(),
            self.files_changed
        ))
    }
}

#[derive(Debug, Clone)]
struct TextEdit {
    start: usize,
    end: usize,
    new: String,
    rule_id: String,
    line: u32,
}

/// Plan and apply automatic fixes.
pub fn apply_fixes(project: &Project, options: &FixOptions) -> Result<FixReport, Error> {
    let analysis = ProjectAnalysis::build(project);
    let mut report = FixReport {
        dry_run: options.dry_run,
        ..FixReport::default()
    };

    for file in &project.files {
        let mut edits: Vec<TextEdit> = Vec::new();
        for hit in flow::bell001_hits(file, &analysis) {
            if is_suppressed_at(project, file, "BELL001", hit.span.start().line as u32) {
                continue;
            }
            for site in hit.fixes {
                push_site(file, &mut edits, site, "BELL001");
            }
        }
        if options.review && !is_test_file(&file.relative_path) {
            for hit in flow::bell003_hits(file, &analysis) {
                if is_suppressed_at(project, file, "BELL003", hit.span.start().line as u32) {
                    continue;
                }
                for site in hit.fixes {
                    push_site(file, &mut edits, site, "BELL003");
                }
            }
            bell002_review_edits(project, file, &mut edits);
        }
        let mut edits = dedup_and_sort(edits);
        if edits.is_empty() {
            continue;
        }
        let new_text = apply_edits(&file.text, &edits);
        if new_text == file.text {
            continue;
        }
        for edit in edits.drain(..) {
            report.edits.push(FixEdit {
                file: display_relative(&file.relative_path),
                line: edit.line,
                rule_id: edit.rule_id,
                old: file.text[edit.start..edit.end].to_string(),
                new: edit.new,
            });
        }
        report.files_changed += 1;
        if !options.dry_run {
            fs::write(&file.path, new_text).map_err(|source| Error::Io {
                path: file.path.clone(),
                source,
            })?;
        }
    }
    Ok(report)
}

fn push_site(file: &SourceFile, edits: &mut Vec<TextEdit>, site: flow::FixSite, rule_id: &str) {
    let Some((start, end)) = flow::span_byte_range(&file.text, site.span) else {
        return;
    };
    if file.text[start..end] == site.replacement {
        return;
    }
    edits.push(TextEdit {
        start,
        end,
        new: site.replacement,
        rule_id: rule_id.to_string(),
        line: site.span.start().line as u32,
    });
}

fn dedup_and_sort(mut edits: Vec<TextEdit>) -> Vec<TextEdit> {
    edits.sort_by(|a, b| (a.start, a.end, &a.new).cmp(&(b.start, b.end, &b.new)));
    edits.dedup_by(|a, b| a.start == b.start && a.end == b.end && a.new == b.new);
    let mut result: Vec<TextEdit> = Vec::new();
    for edit in edits {
        if let Some(previous) = result.last() {
            let overlap = if edit.start == edit.end && previous.start == previous.end {
                edit.start == previous.start
            } else if edit.start == edit.end {
                previous.start < edit.start && edit.start < previous.end
            } else if previous.start == previous.end {
                edit.start < previous.start && previous.start < edit.end
            } else {
                edit.start < previous.end
            };
            if overlap {
                continue;
            }
        }
        result.push(edit);
    }
    result
}

fn apply_edits(text: &str, edits: &[TextEdit]) -> String {
    let mut out = text.to_string();
    for edit in edits.iter().rev() {
        out.replace_range(edit.start..edit.end, &edit.new);
    }
    out
}

/// Opt-in BELL002 fix: change the destination type to `MuxedAddress` and
/// shadow the parameter with its base address at the top of the function.
///
/// The fix is skipped for trait impls, type aliases, suppressed findings, and
/// functions that read `.id()` on the parameter. It is a starting point for
/// review, not a proof.
fn bell002_review_edits(project: &Project, file: &SourceFile, edits: &mut Vec<TextEdit>) {
    let text = &file.text;
    let mut groups: Vec<(&syn::Block, Vec<String>)> = Vec::new();
    for flagged in flagged_params(file) {
        if flagged.trait_impl || !flagged.raw_address {
            continue;
        }
        if function_reads_id_on(flagged.function_block, &flagged.param_name) {
            continue;
        }
        if is_suppressed_at(project, file, "BELL002", flagged.span.start().line as u32) {
            continue;
        }
        let Some((start, end)) = flow::span_byte_range(text, flagged.type_span) else {
            continue;
        };
        edits.push(TextEdit {
            start,
            end,
            new: "soroban_sdk::MuxedAddress".to_string(),
            rule_id: "BELL002".to_string(),
            line: flagged.type_span.start().line as u32,
        });
        if let Some(group) = groups
            .iter_mut()
            .find(|(block, _)| std::ptr::eq(*block, flagged.function_block))
        {
            group.1.push(flagged.param_name);
        } else {
            groups.push((flagged.function_block, vec![flagged.param_name]));
        }
    }

    for (block, names) in groups {
        let open_span = block.brace_token.span.open();
        let Some((brace_start, _)) = flow::span_byte_range(text, open_span) else {
            continue;
        };
        let line_start = text[..brace_start]
            .rfind('\n')
            .map(|index| index + 1)
            .unwrap_or(0);
        let line_prefix = &text[line_start..brace_start];
        let indent: String = line_prefix
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .collect();
        let indent = format!("{indent}    ");
        let mut insert = String::new();
        for name in names {
            insert.push_str(&format!("\n{indent}let {name} = {name}.address();"));
        }
        edits.push(TextEdit {
            start: brace_start + 1,
            end: brace_start + 1,
            new: insert,
            rule_id: "BELL002".to_string(),
            line: open_span.start().line as u32,
        });
    }
}

fn function_reads_id_on(block: &syn::Block, param: &str) -> bool {
    #[derive(Default)]
    struct IdReader<'a> {
        param: &'a str,
        found: bool,
    }
    impl<'ast> Visit<'ast> for IdReader<'_> {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            if call.method == "id"
                && call.args.is_empty()
                && receiver_is_param(&call.receiver, self.param)
            {
                self.found = true;
            }
            visit::visit_expr_method_call(self, call);
        }
    }
    let mut reader = IdReader {
        param,
        found: false,
    };
    reader.visit_block(block);
    reader.found
}

fn receiver_is_param(expr: &Expr, param: &str) -> bool {
    match expr {
        Expr::Path(path) => path.path.get_ident().is_some_and(|ident| ident == param),
        Expr::Reference(reference) => receiver_is_param(&reference.expr, param),
        Expr::Paren(paren) => receiver_is_param(&paren.expr, param),
        Expr::Group(group) => receiver_is_param(&group.expr, param),
        Expr::MethodCall(call) if call.method == "clone" && call.args.is_empty() => {
            receiver_is_param(&call.receiver, param)
        }
        Expr::Field(field) => receiver_is_param(&field.base, param),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{scan, ScanOptions};
    use crate::Severity;

    fn options() -> ScanOptions {
        ScanOptions {
            tool_version: "0.0.0-test".to_string(),
            started_at: "2026-12-30T00:00:00Z".to_string(),
        }
    }

    fn count(report: &crate::ScanReport, rule: &str) -> usize {
        report
            .findings
            .iter()
            .filter(|finding| finding.rule_id == rule)
            .count()
    }

    #[test]
    fn fixes_bell001_direct_and_tuple_keys() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        fs::create_dir_all(&src).expect("src");
        let path = src.join("lib.rs");
        fs::write(
            &path,
            r#"use soroban_sdk::{contractimpl, symbol_short, Env, MuxedAddress};

#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        env.storage().persistent().set(&to, &amount);
    }

    pub fn record(env: Env, to: MuxedAddress, amount: i128) {
        let key = (symbol_short!("dep"), to);
        env.storage().persistent().set(&key, &amount);
    }
}
"#,
        )
        .expect("write");
        let project = Project::load(dir.path(), None).expect("load");
        let before = scan(&project, &options());
        assert_eq!(count(&before, "BELL001"), 2);

        let report = apply_fixes(&project, &FixOptions::default()).expect("fix");
        assert_eq!(report.files_changed, 1);
        assert_eq!(report.edits.len(), 2);
        assert!(report.edits.iter().all(|edit| edit.rule_id == "BELL001"));
        let after_text = fs::read_to_string(&path).expect("read");
        assert!(after_text.contains("set(&to.address(), &amount)"));
        assert!(after_text.contains("(symbol_short!(\"dep\"), to.address())"));

        let project = Project::load(dir.path(), None).expect("reload");
        let after = scan(&project, &options());
        assert_eq!(count(&after, "BELL001"), 0);
    }

    #[test]
    fn skips_bell001_when_the_key_comes_from_a_helper() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        fs::create_dir_all(&src).expect("src");
        let path = src.join("lib.rs");
        let source = r#"struct Key { owner: MuxedAddress }

fn key_for(to: &MuxedAddress) -> Key {
    Key { owner: to.clone() }
}

pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
    let key = key_for(&to);
    env.storage().persistent().set(&key, &amount);
}
"#;
        fs::write(&path, source).expect("write");
        let project = Project::load(dir.path(), None).expect("load");
        let report = apply_fixes(&project, &FixOptions::default()).expect("fix");
        assert!(report.edits.is_empty());
        assert_eq!(fs::read_to_string(&path).expect("read"), source);
    }

    #[test]
    fn dry_run_reports_edits_without_writing() {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::write(
            dir.path().join("lib.rs"),
            "pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {\n    env.storage().persistent().set(&to, &amount);\n}\n",
        )
        .expect("write");
        let project = Project::load(dir.path(), None).expect("load");
        let before = fs::read_to_string(dir.path().join("lib.rs")).expect("read");
        let report = apply_fixes(
            &project,
            &FixOptions {
                review: false,
                dry_run: true,
            },
        )
        .expect("fix");
        assert_eq!(report.edits.len(), 1);
        assert_eq!(report.files_changed, 1);
        assert!(report
            .note()
            .expect("note")
            .starts_with("Would apply 1 fix"));
        assert_eq!(
            fs::read_to_string(dir.path().join("lib.rs")).expect("read"),
            before
        );
    }

    #[test]
    fn review_fixes_are_opt_in_for_bell002() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        fs::create_dir_all(&src).expect("src");
        let path = src.join("lib.rs");
        fs::write(
            &path,
            r#"#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: Address, amount: i128) {
        let key = (symbol_short!("dep"), to);
        env.storage().persistent().set(&key, &amount);
    }
}
"#,
        )
        .expect("write");
        let project = Project::load(dir.path(), None).expect("load");
        let before = scan(&project, &options());
        assert_eq!(count(&before, "BELL002"), 1);

        let report = apply_fixes(&project, &FixOptions::default()).expect("fix");
        assert!(
            report.edits.is_empty(),
            "BELL002 must not be fixed without --fix-review"
        );

        let report = apply_fixes(
            &project,
            &FixOptions {
                review: true,
                dry_run: false,
            },
        )
        .expect("review fix");
        assert!(report.edits.iter().any(|edit| edit.rule_id == "BELL002"));
        let after_text = fs::read_to_string(&path).expect("read");
        assert!(after_text.contains("to: soroban_sdk::MuxedAddress"));
        assert!(after_text.contains("let to = to.address();"));

        let project = Project::load(dir.path(), None).expect("reload");
        let after = scan(&project, &options());
        assert_eq!(count(&after, "BELL002"), 0);
        assert_eq!(count(&after, "BELL001"), 0);
        assert_eq!(after.summary.findings_by_severity.error, 0);
        assert_eq!(
            after
                .findings
                .iter()
                .filter(|f| f.severity == Severity::Error)
                .count(),
            0
        );
    }

    #[test]
    fn suppressed_findings_are_not_fixed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        fs::create_dir_all(&src).expect("src");
        let a_path = src.join("a.rs");
        let b_path = src.join("b.rs");
        let source = "pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {\n    env.storage().persistent().set(&to, &amount);\n}\n";
        fs::write(&a_path, source).expect("write a");
        fs::write(
            &b_path,
            format!("// bellcheck: allow-file(BELL001)\n{source}"),
        )
        .expect("write b");
        fs::write(
            dir.path().join("bellcheck.toml"),
            "[suppress]\nBELL001 = [\"src/a.rs\"]\n",
        )
        .expect("config");
        let project = Project::load(dir.path(), None).expect("load");
        let report = apply_fixes(&project, &FixOptions::default()).expect("fix");
        assert!(report.edits.is_empty());
        assert_eq!(fs::read_to_string(&a_path).expect("read a"), source);
        assert!(fs::read_to_string(&b_path)
            .expect("read b")
            .starts_with("// bellcheck: allow-file(BELL001)"));
    }

    #[test]
    fn suppressed_bell002_is_not_fixed_by_review() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        fs::create_dir_all(&src).expect("src");
        let path = src.join("lib.rs");
        let source = "#[contractimpl]\nimpl Vault {\n    pub fn deposit(env: Env, to: Address, amount: i128) {\n        env.storage().persistent().set(&to, &amount);\n    }\n}\n";
        fs::write(&path, source).expect("write");
        fs::write(
            dir.path().join("bellcheck.toml"),
            "[suppress]\nBELL002 = [\"src\"]\n",
        )
        .expect("config");
        let project = Project::load(dir.path(), None).expect("load");
        let report = apply_fixes(
            &project,
            &FixOptions {
                review: true,
                dry_run: false,
            },
        )
        .expect("fix");
        assert!(report.edits.is_empty());
        assert_eq!(fs::read_to_string(&path).expect("read"), source);
    }

    #[test]
    fn composite_key_with_another_use_is_left_alone() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("lib.rs");
        let source = "pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {\n    let key = (symbol_short!(\"dep\"), to);\n    log(key.clone());\n    env.storage().persistent().set(&key, &amount);\n}\n";
        fs::write(&path, source).expect("write");
        let project = Project::load(dir.path(), None).expect("load");
        let report = apply_fixes(&project, &FixOptions::default()).expect("fix");
        assert!(report.edits.is_empty());
        assert_eq!(fs::read_to_string(&path).expect("read"), source);
        let after = scan(
            &Project::load(dir.path(), None).expect("reload"),
            &options(),
        );
        assert_eq!(count(&after, "BELL001"), 1);
    }

    #[test]
    fn review_fixes_replace_flagged_id_reads_for_bell003() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("lib.rs");
        fs::write(
            &path,
            r#"pub fn deposit(env: Env, to: MuxedAddress) {
    let id = to.id();
    env.storage().persistent().set(&id, &1u64);
}
"#,
        )
        .expect("write");
        let project = Project::load(dir.path(), None).expect("load");
        let before = scan(&project, &options());
        assert_eq!(count(&before, "BELL003"), 1);

        let report = apply_fixes(&project, &FixOptions::default()).expect("fix");
        assert!(report.edits.is_empty());

        let report = apply_fixes(
            &project,
            &FixOptions {
                review: true,
                dry_run: false,
            },
        )
        .expect("review fix");
        assert!(report.edits.iter().any(|edit| edit.rule_id == "BELL003"));
        let after_text = fs::read_to_string(&path).expect("read");
        assert!(after_text.contains("to.address()"));
        assert!(!after_text.contains("to.id()"));

        let project = Project::load(dir.path(), None).expect("reload");
        let after = scan(&project, &options());
        assert_eq!(count(&after, "BELL003"), 0);
    }
}
