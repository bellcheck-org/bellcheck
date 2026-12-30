//! Suppression config: an optional `bellcheck.toml` and inline allow comments.
//!
//! `bellcheck.toml` lives in the scanned root and lists paths per rule:
//!
//! ```toml
//! [suppress]
//! BELL002 = ["contracts/legacy", "contracts/vault/src/lib.rs:12"]
//! BELL003 = ["*"]
//! ```
//!
//! An entry is a file, a directory or `path:line`. `*` suppresses the rule in
//! every file. A source comment `// bellcheck: allow(BELL002)` suppresses the
//! rule on that line and the next line. `// bellcheck: allow-file(BELL002)`
//! suppresses the rule in the whole file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::Finding;
use crate::project::{display_relative, Project, SourceFile};
use crate::rules;
use crate::Error;

/// Name of the optional suppression file in the scanned root.
pub const CONFIG_FILE_NAME: &str = "bellcheck.toml";

/// One suppression entry from a config file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuppressTarget {
    /// Path relative to the scanned root, with forward slashes. `*` matches every finding.
    pub path: String,
    /// Optional 1-based line number. `None` matches the whole file or directory.
    pub line: Option<u32>,
}

/// Parsed `bellcheck.toml` suppression rules.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuppressionConfig {
    /// Entries per rule id, sorted by id.
    pub entries: BTreeMap<String, Vec<SuppressTarget>>,
    /// Config file path when one was loaded.
    pub source: Option<PathBuf>,
}

impl SuppressionConfig {
    /// Load `bellcheck.toml` from the scanned root (or the parent of a file target).
    ///
    /// Returns an empty config when the file does not exist.
    pub fn load(root: &Path) -> Result<Self, Error> {
        let dir = if root.is_file() {
            root.parent().unwrap_or(root)
        } else {
            root
        };
        let path = dir.join(CONFIG_FILE_NAME);
        if !path.is_file() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&path).map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        let mut config = Self::parse(&text).map_err(|message| Error::Config {
            path: path.clone(),
            message,
        })?;
        config.source = Some(path);
        Ok(config)
    }

    /// Parse the text of a `bellcheck.toml` file.
    ///
    /// Only a `[suppress]` section with `RULE = ["path", ...]` entries is
    /// supported. Each entry sits on one line.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut entries: BTreeMap<String, Vec<SuppressTarget>> = BTreeMap::new();
        let mut in_suppress = false;
        for (index, raw) in text.lines().enumerate() {
            let line_no = index + 1;
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                if line == "[suppress]" {
                    in_suppress = true;
                    continue;
                }
                return Err(format!(
                    "line {line_no}: unknown section `{line}`; only [suppress] is supported"
                ));
            }
            if !in_suppress {
                return Err(format!(
                    "line {line_no}: expected [suppress] before entries"
                ));
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!("line {line_no}: expected `RULE = [\"path\", ...]`"));
            };
            let rule = key.trim();
            if rules::rule_meta(rule).is_none() {
                return Err(format!("line {line_no}: unknown rule `{rule}`"));
            }
            let items = parse_array(value.trim(), line_no)?;
            let list = entries.entry(rule.to_string()).or_default();
            for item in items {
                list.push(parse_target(&item, line_no)?);
            }
        }
        Ok(Self {
            entries,
            source: None,
        })
    }
}

/// Summary of findings removed by suppressions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuppressionSummary {
    /// Total number of findings removed.
    pub total: usize,
    /// Removed findings per rule id, sorted by id.
    pub by_rule: BTreeMap<String, usize>,
}

impl SuppressionSummary {
    /// Report note for the suppressed findings, or `None` when nothing was suppressed.
    pub fn note(&self) -> Option<String> {
        if self.total == 0 {
            return None;
        }
        let per_rule = self
            .by_rule
            .iter()
            .map(|(rule, count)| format!("{rule}={count}"))
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!(
            "Suppressed {} finding(s) by bellcheck.toml or inline allow comments: {per_rule}.",
            self.total
        ))
    }
}

/// Remove findings that match `bellcheck.toml` or an inline allow comment.
///
/// The project must come from [`Project::load`], which reads `bellcheck.toml`
/// and keeps the source text used for inline comments.
pub fn apply_suppressions(project: &Project, findings: &mut Vec<Finding>) -> SuppressionSummary {
    let inline: BTreeMap<String, FileDirectives> = project
        .files
        .iter()
        .map(|file| {
            (
                display_relative(&file.relative_path),
                parse_inline(&file.text),
            )
        })
        .collect();
    let mut summary = SuppressionSummary::default();
    findings.retain(|finding| {
        let suppressed = is_suppressed(finding, &project.config, &inline);
        if suppressed {
            summary.total += 1;
            *summary.by_rule.entry(finding.rule_id.clone()).or_insert(0) += 1;
        }
        !suppressed
    });
    summary
}

/// Allow directives parsed from one source file.
#[derive(Debug, Default)]
struct FileDirectives {
    allow_file: BTreeSet<String>,
    allow_lines: BTreeMap<u32, BTreeSet<String>>,
}

/// Parse `// bellcheck: allow(...)` and `// bellcheck: allow-file(...)` comments.
fn parse_inline(text: &str) -> FileDirectives {
    let mut directives = FileDirectives::default();
    for (index, line) in text.lines().enumerate() {
        let Some(start) = line.find("//") else {
            continue;
        };
        let comment = line[start + 2..].trim_start();
        let Some(rest) = comment.strip_prefix("bellcheck:") else {
            continue;
        };
        let rest = rest.trim_start();
        let (file_scope, rest) = if let Some(rest) = rest.strip_prefix("allow-file(") {
            (true, rest)
        } else if let Some(rest) = rest.strip_prefix("allow(") {
            (false, rest)
        } else {
            continue;
        };
        let Some((ids, _)) = rest.split_once(')') else {
            continue;
        };
        let line_no = (index + 1) as u32;
        for id in ids.split(',') {
            let id = id.trim();
            if rules::rule_meta(id).is_none() {
                continue;
            }
            if file_scope {
                directives.allow_file.insert(id.to_string());
            } else {
                directives
                    .allow_lines
                    .entry(line_no)
                    .or_default()
                    .insert(id.to_string());
                directives
                    .allow_lines
                    .entry(line_no + 1)
                    .or_default()
                    .insert(id.to_string());
            }
        }
    }
    directives
}

fn is_suppressed(
    finding: &Finding,
    config: &SuppressionConfig,
    inline: &BTreeMap<String, FileDirectives>,
) -> bool {
    let rule = finding.rule_id.as_str();
    let file = finding
        .location
        .as_ref()
        .map(|location| display_relative(&location.file));
    let line = finding.location.as_ref().map(|location| location.line);
    matches_suppression(
        rule,
        file.as_deref(),
        line,
        config,
        file.as_deref().and_then(|path| inline.get(path)),
    )
}

/// True when a finding at `rule_id` and `line` in `file` is suppressed by
/// `bellcheck.toml` or an inline allow comment.
pub fn is_suppressed_at(project: &Project, file: &SourceFile, rule_id: &str, line: u32) -> bool {
    let inline = parse_inline(&file.text);
    let file_path = display_relative(&file.relative_path);
    matches_suppression(
        rule_id,
        Some(&file_path),
        Some(line),
        &project.config,
        Some(&inline),
    )
}

fn matches_suppression(
    rule: &str,
    file: Option<&str>,
    line: Option<u32>,
    config: &SuppressionConfig,
    inline: Option<&FileDirectives>,
) -> bool {
    if let Some(targets) = config.entries.get(rule) {
        for target in targets {
            if target.path == "*" {
                return true;
            }
            if let Some(file_path) = file {
                let path_matches =
                    file_path == target.path || file_path.starts_with(&format!("{}/", target.path));
                if path_matches && target.line.is_none_or(|wanted| line == Some(wanted)) {
                    return true;
                }
            }
        }
    }
    if let (Some(line_no), Some(directives)) = (line, inline) {
        if directives.allow_file.contains(rule)
            || directives
                .allow_lines
                .get(&line_no)
                .is_some_and(|ids| ids.contains(rule))
        {
            return true;
        }
    }
    false
}

/// Drop a `#` comment that is not inside a quoted string.
fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (index, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..index],
            _ => {}
        }
    }
    line
}

/// Parse one `["path", ...]` array value on a single line.
fn parse_array(value: &str, line_no: usize) -> Result<Vec<String>, String> {
    let Some(inner) = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return Err(format!("line {line_no}: expected an array like [\"path\"]"));
    };
    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in inner.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                if !in_quotes {
                    items.push(std::mem::take(&mut current));
                    current.clear();
                }
            }
            ',' if !in_quotes => {}
            _ if in_quotes => current.push(ch),
            _ if ch.is_whitespace() => {}
            _ => {
                return Err(format!(
                    "line {line_no}: unexpected `{ch}` outside quotes in the array"
                ));
            }
        }
    }
    if in_quotes {
        return Err(format!("line {line_no}: unterminated string"));
    }
    Ok(items)
}

/// Parse one suppression entry: `path`, `path:line` or `*`.
fn parse_target(raw: &str, line_no: usize) -> Result<SuppressTarget, String> {
    let item = raw.trim();
    if item.is_empty() {
        return Err(format!("line {line_no}: empty path in suppression list"));
    }
    let (path_part, line) = match item.rsplit_once(':') {
        Some((path, digits))
            if !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit()) =>
        {
            let line: u32 = digits
                .parse()
                .map_err(|_| format!("line {line_no}: invalid line number in `{item}`"))?;
            if line == 0 {
                return Err(format!(
                    "line {line_no}: line numbers start at 1 in `{item}`"
                ));
            }
            (path, Some(line))
        }
        _ => (item, None),
    };
    let path = normalize_path(path_part)
        .ok_or_else(|| format!("line {line_no}: invalid suppression path `{item}`"))?;
    Ok(SuppressTarget { path, line })
}

/// Normalize a relative config path to forward slashes with no `.` or `..` parts.
fn normalize_path(raw: &str) -> Option<String> {
    let cleaned = raw.trim().replace('\\', "/");
    if cleaned == "*" {
        return Some("*".to_string());
    }
    if cleaned.is_empty() || cleaned.starts_with('/') || cleaned.contains(':') {
        return None;
    }
    let mut parts = Vec::new();
    for part in cleaned.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_paths_directories_and_lines() {
        let config = SuppressionConfig::parse(
            r#"
# Legacy deposit takes a plain G address by design.
[suppress]
BELL002 = ["contracts/legacy", "contracts/vault/src/lib.rs:12"]
BELL003 = ["*"]
"#,
        )
        .expect("parse");
        assert_eq!(
            config.entries.get("BELL002"),
            Some(&vec![
                SuppressTarget {
                    path: "contracts/legacy".to_string(),
                    line: None,
                },
                SuppressTarget {
                    path: "contracts/vault/src/lib.rs".to_string(),
                    line: Some(12),
                },
            ])
        );
        assert_eq!(
            config.entries.get("BELL003"),
            Some(&vec![SuppressTarget {
                path: "*".to_string(),
                line: None,
            }])
        );
    }

    #[test]
    fn normalizes_backslashes_and_dots() {
        let config =
            SuppressionConfig::parse("[suppress]\nBELL002 = [\".\\\\src\\\\lib.rs\", \"dir/\"]\n")
                .expect("parse");
        let entries = config.entries.get("BELL002").expect("entries");
        assert_eq!(entries[0].path, "src/lib.rs");
        assert_eq!(entries[1].path, "dir");
    }

    #[test]
    fn rejects_an_unknown_rule() {
        let err = SuppressionConfig::parse("[suppress]\nBELL999 = [\"src\"]\n").unwrap_err();
        assert!(err.contains("unknown rule `BELL999`"));
    }

    #[test]
    fn rejects_an_unknown_section() {
        let err = SuppressionConfig::parse("[allow]\nBELL002 = [\"src\"]\n").unwrap_err();
        assert!(err.contains("unknown section"));
    }

    #[test]
    fn rejects_entries_before_the_section() {
        let err = SuppressionConfig::parse("BELL002 = [\"src\"]\n").unwrap_err();
        assert!(err.contains("expected [suppress]"));
    }

    #[test]
    fn rejects_bad_paths_and_line_numbers() {
        for (text, wanted) in [
            (
                "[suppress]\nBELL002 = [\"/abs/path\"]\n",
                "invalid suppression path",
            ),
            (
                "[suppress]\nBELL002 = [\"../outside\"]\n",
                "invalid suppression path",
            ),
            (
                "[suppress]\nBELL002 = [\"src/lib.rs:0\"]\n",
                "line numbers start at 1",
            ),
            ("[suppress]\nBELL002 = [\"\"]\n", "empty path"),
            ("[suppress]\nBELL002 = [\"src\"\n", "expected an array"),
            ("[suppress]\nBELL002 = \"src\"\n", "expected an array"),
        ] {
            let err = SuppressionConfig::parse(text).unwrap_err();
            assert!(err.contains(wanted), "got: {err}");
        }
    }

    #[test]
    fn missing_file_is_an_empty_config() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = SuppressionConfig::load(dir.path()).expect("load");
        assert!(config.entries.is_empty());
        assert!(config.source.is_none());
    }

    #[test]
    fn is_suppressed_at_matches_config_and_inline_comments() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("src");
        fs::create_dir_all(&src).expect("src");
        fs::write(
            src.join("lib.rs"),
            "// bellcheck: allow(BELL001)\npub fn f() {}\n",
        )
        .expect("write");
        fs::write(
            dir.path().join("bellcheck.toml"),
            "[suppress]\nBELL003 = [\"src\"]\n",
        )
        .expect("config");
        let project = Project::load(dir.path(), None).expect("load");
        let file = &project.files[0];
        assert!(is_suppressed_at(&project, file, "BELL001", 2));
        assert!(!is_suppressed_at(&project, file, "BELL002", 2));
        assert!(is_suppressed_at(&project, file, "BELL003", 99));
    }

    #[test]
    fn parses_inline_allow_and_allow_file() {
        let directives = parse_inline(
            r#"
fn a(to: MuxedAddress) {
    let id = to.id(); // bellcheck: allow(BELL003)
    // bellcheck: allow(BELL002, BELL003)
    let other = to.id();
    // bellcheck: allow-file(BELL001)
    // bellcheck: allow(BELL999)
}
"#,
        );
        assert!(directives.allow_file.contains("BELL001"));
        assert!(!directives.allow_file.contains("BELL999"));
        assert!(directives.allow_lines[&3].contains("BELL003"));
        assert!(directives.allow_lines[&4].contains("BELL003"));
        assert!(directives.allow_lines[&5].contains("BELL002"));
        assert!(!directives.allow_lines.contains_key(&2));
    }
}
