//! Command-line interface definition for swe-harness.
//!
//! Declares the commands and their arguments. Execution lives in the feature
//! modules (`check`, `rules::compile`); this module is parsing only.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::config::Level;

/// Top-level CLI parser.
#[derive(Debug, Parser)]
#[command(name = "swe-harness", version, about = "Enforces the agent-swe-harness rule set.")]
pub struct Cli {
    /// The subcommand to run.
    #[command(subcommand)]
    pub command: Command,
}

/// The available subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Scaffold the harness into a repository.
    Init(InitArgs),
    /// Remove what `init` installed: hooks, scaffold, gitignore lines, skill, and agent.
    Uninstall(UninstallArgs),
    /// Check files against the deterministic rule set.
    Check(CheckArgs),
    /// Print the harness scorecard for the given paths.
    Score(ScoreArgs),
    /// Run the installed external linters for the repo's languages.
    Lint(LintArgs),
    /// Author task briefs and report their ambiguity state.
    Plan(PlanArgs),
    /// Inspect and validate the concept registry.
    Registry(RegistryArgs),
    /// Report a package's latest version from its registry.
    Deps(DepsArgs),
    /// Work with the canonical rule set.
    Rules(RulesArgs),
    /// Run as a Claude Code hook handler (the live enforcement surface).
    Hook(HookArgs),
    /// Drive the verification gate: fingerprint the change set and seal verdicts.
    Verify(VerifyArgs),
    /// Route mechanical work to cheaper external tools, or run a command with no model.
    Offload(OffloadArgs),
    /// Manage the per-rule, per-file baseline of grandfathered hits (the ratchet).
    Baseline(BaselineArgs),
    /// Emit the semantic graph (constructs per file) of the scanned source, as JSON.
    Graph(GraphArgs),
    /// Validate an AI walkthrough: check every citation resolves to a real construct.
    Explain(ExplainArgs),
}

/// Arguments for `swe-harness offload`.
#[derive(Debug, Args)]
pub struct OffloadArgs {
    /// The offload subcommand to run.
    #[command(subcommand)]
    pub command: OffloadCommand,
    /// Path to the project config file.
    #[arg(long, global = true, default_value = "harness.config.toml")]
    pub config: PathBuf,
}

/// Subcommands under `swe-harness offload`.
#[derive(Debug, Subcommand)]
pub enum OffloadCommand {
    /// List the executors and whether each is available for text and edit tasks.
    Status,
    /// Hand a mechanical task to the cheapest available executor.
    Task(OffloadTaskArgs),
    /// Run a command with no model, wait for it, and print its exit status and a bounded log tail.
    Exec {
        /// Seconds to wait before killing the command; defaults to `[offload] timeout_secs`.
        #[arg(long)]
        timeout: Option<u64>,
        /// The command and its arguments, run directly without a shell.
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
}

/// Arguments for `swe-harness offload task`.
#[derive(Debug, Args)]
pub struct OffloadTaskArgs {
    /// What kind of mechanical task this is.
    #[arg(value_enum)]
    pub kind: TaskKind,
    /// The exact instruction for the executor.
    pub instruction: String,
    /// How capable a model the task needs.
    #[arg(long, value_enum, default_value = "low")]
    pub level: Level,
    /// A file whose contents are appended to the prompt (repeatable).
    #[arg(long)]
    pub input: Vec<PathBuf>,
    /// Report which executor would run without running it.
    #[arg(long)]
    pub dry_run: bool,
}

/// The kinds of task that may be offloaded; anything else stays with the orchestrating model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TaskKind {
    /// Write text from supplied inputs: a commit message, pull request text, or a formatted report.
    Draft,
    /// Summarize long logs or command output.
    Digest,
    /// Move or rename files and update references to the moved paths.
    Move,
    /// Apply an exact, mechanical replacement across files.
    Replace,
}

/// Arguments for `swe-harness explain`.
#[derive(Debug, Args)]
pub struct ExplainArgs {
    /// The walkthrough JSON file to validate.
    pub walkthrough: PathBuf,
    /// Paths to scan for the semantic graph; defaults to the current directory.
    #[arg(long = "scan", default_value = ".")]
    pub paths: Vec<PathBuf>,
    /// Path to the project config file.
    #[arg(long, default_value = "harness.config.toml")]
    pub config: PathBuf,
}

/// Arguments for `swe-harness graph`.
#[derive(Debug, Args)]
pub struct GraphArgs {
    /// Paths to scan; defaults to the current directory.
    #[arg(default_value = ".")]
    pub paths: Vec<PathBuf>,
    /// Path to the project config file.
    #[arg(long, default_value = "harness.config.toml")]
    pub config: PathBuf,
    /// Emit the package-level view (directories rolled up) instead of per-file nodes.
    #[arg(long)]
    pub packages: bool,
    /// Emit the symbol index (every definition keyed by name) instead of the graph.
    #[arg(long)]
    pub symbols: bool,
}

/// Arguments for `swe-harness baseline`.
#[derive(Debug, Args)]
pub struct BaselineArgs {
    /// The baseline subcommand to run.
    #[command(subcommand)]
    pub command: BaselineCommand,
}

/// Subcommands under `swe-harness baseline`.
#[derive(Debug, Subcommand)]
pub enum BaselineCommand {
    /// Recompute the baseline counts from the current findings, keeping the header.
    Update(BaselineUpdateArgs),
}

/// Arguments for `swe-harness baseline update`.
#[derive(Debug, Args)]
pub struct BaselineUpdateArgs {
    /// Paths to scan when recomputing counts; defaults to the current directory.
    #[arg(default_value = ".")]
    pub paths: Vec<PathBuf>,
    /// Path to the project config file.
    #[arg(long, default_value = "harness.config.toml")]
    pub config: PathBuf,
    /// Path to the canonical rule set, used for effective tiers.
    #[arg(long, default_value = "rules/rules.toml")]
    pub rules: PathBuf,
}

/// Arguments for `swe-harness hook`.
#[derive(Debug, Args)]
pub struct HookArgs {
    /// The hook event this invocation handles.
    #[command(subcommand)]
    pub event: HookEvent,
    /// Path to the project config file.
    #[arg(long, global = true, default_value = "harness.config.toml")]
    pub config: PathBuf,
    /// Path to the canonical rule set, used for effective tiers.
    #[arg(long, global = true, default_value = "rules/rules.toml")]
    pub rules: PathBuf,
}

/// The Claude Code hook events the harness handles.
#[derive(Debug, Clone, Copy, Subcommand)]
pub enum HookEvent {
    /// PostToolUse on an edit: check the edited file and feed violations back to Claude.
    PostEdit,
    /// PostToolUse on a shell command: fold any source file it changed into the change set.
    PostBash,
    /// PreToolUse on a shell command: apply the command guard (deny/ask rules).
    PreToolUse,
    /// Stop: block the turn from ending until the change set is verified.
    Stop,
    /// SessionStart: inject the live rules and gate state into the session.
    SessionStart,
}

/// Arguments for `swe-harness verify`.
#[derive(Debug, Args)]
pub struct VerifyArgs {
    /// The verify subcommand to run.
    #[command(subcommand)]
    pub command: VerifyCommand,
    /// Path to the project config file.
    #[arg(long, global = true, default_value = "harness.config.toml")]
    pub config: PathBuf,
}

/// Subcommands under `swe-harness verify`.
#[derive(Debug, Clone, Subcommand)]
pub enum VerifyCommand {
    /// Print the fingerprint of the current uncommitted change set.
    Fingerprint,
    /// List the files in the current uncommitted change set.
    Changed,
    /// Print the gate status (clean, pass, fail, blocked, or unverified).
    Status,
    /// Read per-principle verdicts as JSON on stdin and seal a verdict record.
    Seal,
    /// Spawn the verification swarm itself (one headless agent per dimension) and seal an
    /// attested record, so verdicts are tool-produced rather than pasted.
    Run,
    /// Verify a lane's incoming changes (`git diff HEAD...<ref>`) with the swarm and seal a lane
    /// record keyed to its tip, so the merge gate admits it.
    Lane {
        /// The lane branch or ref to verify (for example `worktree-agent-abc`).
        reference: String,
        /// Seal the lane as passed without running the swarm, recording this reason in the lane
        /// record - a sanctioned override for a change the gate will not converge on.
        #[arg(long)]
        waive: Option<String>,
    },
}

/// Arguments for `swe-harness init`.
#[derive(Debug, Args)]
pub struct InitArgs {
    /// The directory to scaffold the harness into; defaults to the current directory.
    #[arg(default_value = ".")]
    pub dir: PathBuf,
}

/// Shared scan arguments: what to walk, how to render, and which config to load.
///
/// Flattened into every command that walks the source tree (`check`, `score`, `lint`), so
/// the paths/format/config trio has a single definition instead of one copy per command.
#[derive(Debug, Args)]
pub struct ScanArgs {
    /// Paths to scan; defaults to the current directory.
    #[arg(default_value = ".")]
    pub paths: Vec<PathBuf>,
    /// Output format for the report.
    #[arg(long, value_enum, default_value = "text")]
    pub format: OutputFormat,
    /// Path to the project config file.
    #[arg(long, default_value = "harness.config.toml")]
    pub config: PathBuf,
}

/// Arguments for `swe-harness uninstall`.
#[derive(Debug, Args)]
pub struct UninstallArgs {
    /// The directory to uninstall the harness from; defaults to the current directory.
    #[arg(default_value = ".")]
    pub dir: PathBuf,
}

/// Arguments for `swe-harness check`.
#[derive(Debug, Args)]
pub struct CheckArgs {
    /// What to scan, how to render, and which config to load.
    #[command(flatten)]
    pub scan: ScanArgs,
    /// Path to the canonical rule set, used for effective tiers.
    #[arg(long, default_value = "rules/rules.toml")]
    pub rules: PathBuf,
    /// Parity mode: run this command and report its hits that the harness does not.
    #[arg(long)]
    pub parity: Option<String>,
    /// Scan only the current verification change set (the session's touched source files)
    /// instead of the given paths, so pre-existing violations elsewhere do not mask it.
    #[arg(long)]
    pub changed: bool,
}

/// Arguments for `swe-harness score`.
#[derive(Debug, Args)]
pub struct ScoreArgs {
    /// What to scan, how to render, and which config to load.
    #[command(flatten)]
    pub scan: ScanArgs,
    /// Path to the canonical rule set, used for effective tiers.
    #[arg(long, default_value = "rules/rules.toml")]
    pub rules: PathBuf,
}

/// Arguments for `swe-harness lint`.
#[derive(Debug, Args)]
pub struct LintArgs {
    /// What to scan, how to render, and which config to load.
    #[command(flatten)]
    pub scan: ScanArgs,
}

/// Arguments for `swe-harness plan`.
#[derive(Debug, Args)]
pub struct PlanArgs {
    /// The plan subcommand to run.
    #[command(subcommand)]
    pub command: PlanCommand,
    /// Path to the project config file.
    #[arg(long, global = true, default_value = "harness.config.toml")]
    pub config: PathBuf,
}

/// Subcommands under `swe-harness plan`.
#[derive(Debug, Subcommand)]
pub enum PlanCommand {
    /// Create a new dated brief from the template.
    New(PlanNewArgs),
    /// List briefs and whether each has an open ambiguity.
    Status,
}

/// Arguments for `swe-harness plan new`.
#[derive(Debug, Args)]
pub struct PlanNewArgs {
    /// A short slug or title for the brief.
    pub slug: String,
}

/// Arguments for `swe-harness registry`.
#[derive(Debug, Args)]
pub struct RegistryArgs {
    /// The registry subcommand to run.
    #[command(subcommand)]
    pub command: RegistryCommand,
    /// Path to the project config file.
    #[arg(long, global = true, default_value = "harness.config.toml")]
    pub config: PathBuf,
}

/// Subcommands under `swe-harness registry`.
#[derive(Debug, Clone, Copy, Subcommand)]
pub enum RegistryCommand {
    /// List the concepts in the registry.
    List,
    /// Verify that each concept's concrete location still exists.
    Check,
}

/// Arguments for `swe-harness deps`.
#[derive(Debug, Args)]
pub struct DepsArgs {
    /// The package ecosystem to query.
    #[arg(value_enum)]
    pub ecosystem: Ecosystem,
    /// The package name to look up.
    pub package: String,
}

/// A package ecosystem the `deps` command can query.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Ecosystem {
    /// Rust crates on crates.io.
    Crates,
    /// npm packages on the npm registry.
    Npm,
    /// Python packages on PyPI.
    Pypi,
}

impl Ecosystem {
    /// A short label for display.
    pub fn label(self) -> &'static str {
        match self {
            Ecosystem::Crates => "crates.io",
            Ecosystem::Npm => "npm",
            Ecosystem::Pypi => "PyPI",
        }
    }
}

/// Arguments for `swe-harness rules`.
#[derive(Debug, Args)]
pub struct RulesArgs {
    /// The rules subcommand to run.
    #[command(subcommand)]
    pub command: RulesCommand,
}

/// Subcommands under `swe-harness rules`.
#[derive(Debug, Subcommand)]
pub enum RulesCommand {
    /// Compile the canonical rule set into the per-agent docs.
    Compile(CompileArgs),
}

/// Arguments for `swe-harness rules compile`.
#[derive(Debug, Args)]
pub struct CompileArgs {
    /// Path to the canonical rule set.
    #[arg(long, default_value = "rules/rules.toml")]
    pub rules: PathBuf,
    /// Path to the project config file, used for effective tiers.
    #[arg(long, default_value = "harness.config.toml")]
    pub config: PathBuf,
}

/// How a report is rendered.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OutputFormat {
    /// Human-readable text.
    Text,
    /// Machine-readable JSON.
    Json,
}
