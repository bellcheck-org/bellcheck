//! Command line entry point for Bellcheck.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, ExitCode};

use clap::{Args, Parser, Subcommand, ValueEnum};
use semver::Version;

use bellcheck_core::{
    apply_fixes, apply_suppressions, build_report, scan, Finding, FixOptions, Project, ScanOptions,
    ScanReport, Severity, SuppressionSummary, Target,
};
use bellcheck_report::{render, Format};

/// Public testnet RPC endpoint used when `--rpc-url` is not given.
const DEFAULT_RPC_URL: &str = "https://soroban-testnet.stellar.org";

/// Exit code for a clean run (no findings at or above `--fail-on`).
const EXIT_CLEAN: u8 = 0;
/// Exit code when findings reach `--fail-on`.
const EXIT_FINDINGS: u8 = 1;
/// Exit code for a usage error.
const EXIT_USAGE: u8 = 2;
/// Exit code for an internal error.
const EXIT_INTERNAL: u8 = 3;

#[derive(Parser)]
#[command(
    name = "bellcheck",
    version,
    about = "Find Protocol 28 and 30 migration pitfalls in Soroban contracts"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Scan a Soroban crate or workspace (static, offline, no keys)
    Scan(ScanArgs),
    /// Check a contract spec with BELL002C, from Stellar RPC or a local Wasm file
    Chain(ChainArgs),
}

#[derive(Args)]
struct ScanArgs {
    /// Path to the crate or workspace to scan
    path: PathBuf,
    /// Load scan defaults from this TOML file
    #[arg(long, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Output format (default text)
    #[arg(long, value_enum)]
    format: Option<FormatArg>,
    /// Write the report to a file instead of stdout
    #[arg(long, value_name = "FILE")]
    output: Option<PathBuf>,
    /// Exit with code 1 when a finding has this severity or higher
    #[arg(long, value_enum)]
    fail_on: Option<FailOn>,
    /// stellar-cli version for BELL005 (for example 30.0.1). Default: run `stellar --version` from PATH.
    #[arg(long, value_name = "VERSION")]
    stellar_cli: Option<String>,
    /// Apply safe automatic fixes for high-confidence findings (BELL001)
    #[arg(long)]
    fix: bool,
    /// With --fix or alone, also apply opt-in review-prompt fixes (BELL002, BELL003)
    #[arg(long)]
    fix_review: bool,
    /// With --fix, show the edits without writing files
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args)]
struct ChainArgs {
    /// Deployed contract ID (C...). Use alone or with --source; not with --wasm
    contract_id: Option<String>,
    /// Local Wasm file to check instead of a deployed contract (no network)
    #[arg(long, value_name = "FILE")]
    wasm: Option<PathBuf>,
    /// Source tree used to add file and line to findings
    #[arg(long, value_name = "PATH")]
    source: Option<PathBuf>,
    /// Stellar RPC URL
    #[arg(long, value_name = "URL", default_value = DEFAULT_RPC_URL)]
    rpc_url: String,
    /// Output format
    #[arg(long, value_enum, default_value_t = FormatArg::Text)]
    format: FormatArg,
    /// Write the report to a file instead of stdout
    #[arg(long, value_name = "FILE")]
    output: Option<PathBuf>,
    /// Exit with code 1 when a finding has this severity or higher
    #[arg(long, value_enum, default_value_t = FailOn::Error)]
    fail_on: FailOn,
}

#[derive(Clone, Copy, ValueEnum, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum FormatArg {
    Text,
    Json,
    Sarif,
    Html,
}

impl From<FormatArg> for Format {
    fn from(value: FormatArg) -> Self {
        match value {
            FormatArg::Html => Format::Html,
            FormatArg::Text => Format::Text,
            FormatArg::Json => Format::Json,
            FormatArg::Sarif => Format::Sarif,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum FailOn {
    Error,
    Warn,
    Never,
}

enum CliError {
    Usage(String),
    Internal(String),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let code = match run(cli) {
        Ok(code) => code,
        Err(CliError::Usage(message)) => {
            eprintln!("error: {message}");
            EXIT_USAGE
        }
        Err(CliError::Internal(message)) => {
            eprintln!("error: {message}");
            EXIT_INTERNAL
        }
    };
    ExitCode::from(code)
}

fn run(cli: Cli) -> Result<u8, CliError> {
    match cli.command {
        Command::Scan(args) => run_scan(args),
        Command::Chain(args) => run_chain(args),
    }
}

struct ChainOutcome {
    target_kind: &'static str,
    target_value: String,
    label: String,
    wasm_hash: Option<String>,
    executable: String,
    findings: Vec<Finding>,
    function_count: usize,
}

fn run_chain(args: ChainArgs) -> Result<u8, CliError> {
    match (&args.contract_id, &args.wasm) {
        (None, None) => {
            return Err(CliError::Usage(
                "give a contract ID (C...) or --wasm <FILE>".to_string(),
            ));
        }
        (Some(_), Some(_)) => {
            return Err(CliError::Usage(
                "give either a contract ID or --wasm <FILE>, not both".to_string(),
            ));
        }
        _ => {}
    }
    let source_project = match &args.source {
        Some(path) => {
            if !path.exists() {
                return Err(CliError::Usage(format!(
                    "source path not found: {}",
                    path.display()
                )));
            }
            Some(Project::load(path, None).map_err(|err| CliError::Internal(err.to_string()))?)
        }
        None => None,
    };
    let map_error = |err: bellcheck_chain::Error| match err {
        bellcheck_chain::Error::InvalidContractId { .. } => CliError::Usage(err.to_string()),
        other => CliError::Internal(other.to_string()),
    };
    let mut outcome = match (&args.contract_id, &args.wasm) {
        (Some(contract_id), None) => {
            let rpc = bellcheck_chain::RpcClient::new(&args.rpc_url);
            let (fetched, findings, function_count) =
                bellcheck_chain::check_contract(&rpc, contract_id, source_project.as_ref())
                    .map_err(map_error)?;
            ChainOutcome {
                target_kind: "contract",
                target_value: contract_id.clone(),
                label: contract_id.clone(),
                wasm_hash: Some(fetched.wasm_hash),
                executable: fetched.executable,
                findings,
                function_count,
            }
        }
        (None, Some(wasm_path)) => {
            let wasm = fs::read(wasm_path).map_err(|err| {
                CliError::Usage(format!("could not read {}: {err}", wasm_path.display()))
            })?;
            let label = wasm_path.display().to_string();
            let (findings, function_count) =
                bellcheck_chain::check_wasm(&wasm, &label, source_project.as_ref())
                    .map_err(map_error)?;
            ChainOutcome {
                target_kind: "wasm",
                target_value: label.clone(),
                label,
                wasm_hash: None,
                executable: "local Wasm file".to_string(),
                findings,
                function_count,
            }
        }
        _ => unreachable!("checked above"),
    };
    let suppression = match &source_project {
        Some(project) => apply_suppressions(project, &mut outcome.findings),
        None => SuppressionSummary::default(),
    };
    let started_at = now_rfc3339().map_err(CliError::Internal)?;
    let mut notes = vec![
        format!(
            "BELL002C: read {} function(s) from the contract spec of {}.",
            outcome.function_count, outcome.label
        ),
        format!("Executable: {}", outcome.executable),
    ];
    if let Some(note) = suppression.note() {
        notes.push(note);
    }
    if let Some(hash) = &outcome.wasm_hash {
        notes.push(format!("Wasm hash: {hash}"));
    }
    match &args.source {
        Some(path) => notes.push(format!(
            "Source locations matched under {}. Functions or parameters not found in source have no location.",
            path.display()
        )),
        None => notes.push(
            "BELL002C reads spec types and input names only. Pass --source <PATH> to add source file and line."
                .to_string(),
        ),
    }
    let report = build_report(
        outcome.findings,
        Target {
            kind: outcome.target_kind.to_string(),
            value: outcome.target_value,
        },
        env!("CARGO_PKG_VERSION").to_string(),
        started_at,
        notes,
        0,
    );
    let rendered = render(args.format.into(), &report)
        .map_err(|err| CliError::Internal(format!("could not render the report: {err}")))?;
    match &args.output {
        Some(path) => write_output(path, &rendered).map_err(CliError::Internal)?,
        None => print!("{rendered}"),
    }
    Ok(exit_code(args.fail_on, &report))
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct ScanConfig {
    fail_on: Option<FailOn>,
    format: Option<FormatArg>,
    stellar_cli: Option<String>,
}

impl ScanConfig {
    fn load(path: Option<&Path>) -> Result<Self, CliError> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        let raw = fs::read_to_string(path).map_err(|err| {
            CliError::Usage(format!("cannot read config {}: {err}", path.display()))
        })?;
        toml::from_str(&raw)
            .map_err(|err| CliError::Usage(format!("invalid config {}: {err}", path.display())))
    }
}

fn run_scan(args: ScanArgs) -> Result<u8, CliError> {
    if !args.path.exists() {
        return Err(CliError::Usage(format!(
            "path not found: {}",
            args.path.display()
        )));
    }
    let config = ScanConfig::load(args.config.as_deref())?;
    let format = args.format.or(config.format).unwrap_or(FormatArg::Text);
    let fail_on = args.fail_on.or(config.fail_on).unwrap_or(FailOn::Error);
    let do_fix = args.fix || args.fix_review;
    if args.dry_run && !do_fix {
        return Err(CliError::Usage(
            "--dry-run needs --fix or --fix-review".to_string(),
        ));
    }
    let stellar_cli = resolve_stellar_cli(args.stellar_cli.or(config.stellar_cli).as_deref())?;
    let project = Project::load(&args.path, stellar_cli.clone())
        .map_err(|err| CliError::Internal(err.to_string()))?;
    let mut fix_note = None;
    let project = if do_fix {
        let fix_options = FixOptions {
            review: args.fix_review,
            dry_run: args.dry_run,
        };
        let fix_report = apply_fixes(&project, &fix_options)
            .map_err(|err| CliError::Internal(err.to_string()))?;
        if fix_report.edits.is_empty() {
            fix_note = Some("Fix: no automatic fixes were found.".to_string());
        } else {
            for edit in &fix_report.edits {
                let action = if args.dry_run { "would fix" } else { "fixed" };
                eprintln!(
                    "{action} {}:{} [{}] `{}` -> `{}`",
                    edit.file, edit.line, edit.rule_id, edit.old, edit.new
                );
            }
            if let Some(note) = fix_report.note() {
                fix_note = Some(format!("Fix: {note}"));
            }
        }
        if args.dry_run {
            project
        } else {
            Project::load(&args.path, stellar_cli)
                .map_err(|err| CliError::Internal(err.to_string()))?
        }
    } else {
        project
    };
    let started_at = now_rfc3339().map_err(CliError::Internal)?;
    let options = ScanOptions {
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        started_at,
    };
    let mut report = scan(&project, &options);
    if let Some(note) = fix_note {
        report.notes.push(note);
    }
    let rendered = render(format.into(), &report)
        .map_err(|err| CliError::Internal(format!("could not render the report: {err}")))?;
    match &args.output {
        Some(path) => write_output(path, &rendered).map_err(CliError::Internal)?,
        None => print!("{rendered}"),
    }
    Ok(exit_code(fail_on, &report))
}

fn write_output(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            return Err(format!(
                "output directory does not exist: {}",
                parent.display()
            ));
        }
    }
    fs::write(path, contents).map_err(|err| format!("could not write {}: {err}", path.display()))
}

fn exit_code(fail_on: FailOn, report: &ScanReport) -> u8 {
    let threshold = match fail_on {
        FailOn::Error => Some(Severity::Error),
        FailOn::Warn => Some(Severity::Warn),
        FailOn::Never => None,
    };
    match threshold {
        None => EXIT_CLEAN,
        Some(minimum)
            if report
                .findings
                .iter()
                .any(|finding| finding.severity >= minimum) =>
        {
            EXIT_FINDINGS
        }
        Some(_) => EXIT_CLEAN,
    }
}

fn resolve_stellar_cli(explicit: Option<&str>) -> Result<Option<Version>, CliError> {
    match explicit {
        Some(raw) => parse_version(raw).map(Some).ok_or_else(|| {
            CliError::Usage(format!(
                "invalid --stellar-cli version: '{raw}' (expected something like 30.0.1)"
            ))
        }),
        None => Ok(detect_stellar_cli()),
    }
}

/// Run `stellar --version` and parse the first version number from its output.
fn detect_stellar_cli() -> Option<Version> {
    let output = ProcessCommand::new("stellar")
        .arg("--version")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace().find_map(parse_version)
}

fn parse_version(raw: &str) -> Option<Version> {
    let trimmed = raw.trim().trim_start_matches('v');
    if trimmed.is_empty() {
        return None;
    }
    Version::parse(trimmed).ok()
}

fn now_rfc3339() -> Result<String, String> {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|err| format!("could not format the current time: {err}"))
}
