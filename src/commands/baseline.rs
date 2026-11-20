//! The baseline command: recompute the grandfathered-hit counts.
//!
//! `baseline update` runs the deterministic checks over the repo with no grandfathering,
//! tallies the hits per rule and file, and writes them to the baseline file. It is how a
//! repo adopts the harness (freeze today's hits) and how the count is lowered after a fix.

use std::path::Path;

use anyhow::{Context, Result};

use crate::check::{self, baseline};
use crate::cli::{BaselineArgs, BaselineCommand, BaselineUpdateArgs};
use crate::config::HarnessConfig;
use crate::rules::RuleSet;
use crate::source;

/// Dispatch a `baseline` subcommand.
pub fn run(args: &BaselineArgs) -> Result<bool> {
    match &args.command {
        BaselineCommand::Update(update_args) => update(update_args),
    }
}

/// Recompute the baseline from the current raw findings and write it to disk.
fn update(args: &BaselineUpdateArgs) -> Result<bool> {
    // Load config and rules, then walk the source once.
    let config = HarnessConfig::load(&args.config)?;
    let ruleset = RuleSet::load(&args.rules)?;
    let walk = source::gather(&args.paths, &config);
    // Count the raw findings, before any grandfathering.
    let report = check::evaluate_raw(&walk, &config, &ruleset);
    let counts = baseline::counts(&report);
    let content = baseline::render(&counts);
    // Write the baseline file, creating its parent directory as needed.
    let path = Path::new(&config.baseline.path);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
    }
    std::fs::write(path, content).with_context(|| format!("writing {}", path.display()))?;
    println!("baseline written to {} ({} entries)", config.baseline.path, counts.len());
    Ok(true)
}
