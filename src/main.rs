//! Entry point for the swe-harness CLI.
//!
//! Parses command-line arguments and dispatches to the requested command,
//! translating a command's outcome into a process exit code.

mod check;
mod cli;
mod config;
mod lang;
mod lint;
mod report;
mod rules;
mod score;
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
        Command::Check(args) => check::run(&args),
        Command::Score(args) => score::run(&args),
        Command::Lint(args) => lint::run(&args),
        Command::Rules(args) => match args.command {
            RulesCommand::Compile(compile_args) => rules::compile::run(&compile_args),
        },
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
