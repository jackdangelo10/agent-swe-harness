//! Entry point for the swe-harness CLI.
//!
//! Parses command-line arguments and dispatches to the requested command,
//! translating a command's outcome into a process exit code.

mod check;
mod cli;
mod commands;
mod config;
mod glob;
mod lang;
mod report;
mod rules;
mod semantic;
mod source;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Cli, Command, RulesCommand};

/// Parse arguments, run the selected command, and map its result to an exit code.
///
/// Returns `ExitCode::SUCCESS` when the command completes with no blocking findings,
/// and `ExitCode::FAILURE` on a blocking finding or an error.
fn main() -> ExitCode {
    // Parse the command line into the typed CLI model.
    let cli = Cli::parse();
    // Dispatch to the handler for the chosen subcommand.
    let outcome = match cli.command {
        Command::Init(args) => commands::init::run(&args),
        Command::Uninstall(args) => commands::uninstall::run(&args),
        Command::Check(args) => check::run(&args),
        Command::Score(args) => commands::score::run(&args),
        Command::Lint(args) => commands::lint::run(&args),
        Command::Plan(args) => commands::plan::run(&args),
        Command::Registry(args) => commands::registry::run(&args),
        Command::Deps(args) => commands::deps::run(&args),
        Command::Rules(args) => match args.command {
            RulesCommand::Compile(compile_args) => rules::compile::run(&compile_args),
        },
        Command::Hook(args) => commands::hook::run(&args),
        Command::Verify(args) => commands::verify::run(&args),
        Command::Offload(args) => commands::offload::run(&args),
        Command::Baseline(args) => commands::baseline::run(&args),
        Command::Graph(args) => semantic::run(&args),
        Command::Explain(args) => semantic::explain::run(&args),
    };
    // Report any error, then choose the exit code from the outcome.
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("swe-harness: {err:#}");
            ExitCode::FAILURE
        }
    }
}
