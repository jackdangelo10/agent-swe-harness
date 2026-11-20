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
    /// Scaffold the harness into a repository.
    Init(InitArgs),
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
}

/// Arguments for `swe-harness init`.
#[derive(Debug, Args)]
pub struct InitArgs {
    /// The directory to scaffold the harness into; defaults to the current directory.
    #[arg(default_value = ".")]
    pub dir: PathBuf,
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
