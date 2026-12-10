//! The offload command: route mechanical work away from the orchestrating model.
//!
//! `offload exec` runs a command with no model; `offload task` hands a mechanical task to the
//! cheapest available external executor; `offload status` lists the executors. The caller
//! decides what is mechanical, and anything an executor changes faces the normal gate (ADR 0012).

mod exec;
mod executor;
mod process;
mod repo_state;
mod task;

use anyhow::Result;

use crate::cli::{OffloadArgs, OffloadCommand};
use crate::config::{HarnessConfig, Level};
use executor::{resolve, Mode};

/// Run the selected offload subcommand; returns whether the work was done.
pub fn run(args: &OffloadArgs) -> Result<bool> {
    let config = HarnessConfig::load(&args.config)?;
    match &args.command {
        OffloadCommand::Status => status(&config),
        OffloadCommand::Task(task_args) => task::run(&config, task_args),
        OffloadCommand::Exec { timeout, command } => exec::run(&config, *timeout, command),
    }
}

/// Print each executor, in ladder order, with its availability for text and edit tasks.
fn status(config: &HarnessConfig) -> Result<bool> {
    if !config.offload.enabled {
        println!("offload is disabled in [offload]");
        return Ok(true);
    }
    println!("executors, cheapest first (availability at level low):");
    for executor in &config.offload.executor {
        let describe = |mode: Mode| match resolve(executor, mode, Level::Low) {
            Ok(model) if model.is_empty() => "ready".to_string(),
            Ok(model) => format!("ready ({model})"),
            Err(reason) => format!("unavailable ({reason})"),
        };
        println!("  {}\n    text: {}\n    edit: {}", executor.name, describe(Mode::Text), describe(Mode::Edit));
    }
    Ok(true)
}
