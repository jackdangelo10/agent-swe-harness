//! Command-line interface definition for swe-harness.
//!
//! Declares the commands and their arguments. Execution lives in the feature
//! modules (`check`, `rules::compile`); this module is parsing only.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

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
    /// Check files against the deterministic rule set.
    Check(CheckArgs),
    /// Print the harness scorecard for the given paths.
    Score(ScoreArgs),
    /// Run the installed external linters for the repo's languages.
    Lint(LintArgs),
    /// Work with the canonical rule set.
    Rules(RulesArgs),
}

/// Arguments for `swe-harness check`.
#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Paths to check; defaults to the current directory.
    #[arg(default_value = ".")]
    pub paths: Vec<PathBuf>,
    /// Output format for the report.
    #[arg(long, value_enum, default_value = "text")]
    pub format: OutputFormat,
    /// Path to the project config file.
    #[arg(long, default_value = "harness.config.toml")]
    pub config: PathBuf,
    /// Path to the canonical rule set, used for effective tiers.
    #[arg(long, default_value = "rules/rules.toml")]
    pub rules: PathBuf,
}

/// Arguments for `swe-harness score`.
#[derive(Debug, Args)]
pub struct ScoreArgs {
    /// Paths to score; defaults to the current directory.
    #[arg(default_value = ".")]
    pub paths: Vec<PathBuf>,
    /// Output format for the scorecard.
    #[arg(long, value_enum, default_value = "text")]
    pub format: OutputFormat,
    /// Path to the project config file.
    #[arg(long, default_value = "harness.config.toml")]
    pub config: PathBuf,
    /// Path to the canonical rule set, used for effective tiers.
    #[arg(long, default_value = "rules/rules.toml")]
    pub rules: PathBuf,
}

/// Arguments for `swe-harness lint`.
#[derive(Debug, Args)]
pub struct LintArgs {
    /// Paths to lint; defaults to the current directory.
    #[arg(default_value = ".")]
    pub paths: Vec<PathBuf>,
    /// Output format for the findings.
    #[arg(long, value_enum, default_value = "text")]
    pub format: OutputFormat,
    /// Path to the project config file.
    #[arg(long, default_value = "harness.config.toml")]
    pub config: PathBuf,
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
