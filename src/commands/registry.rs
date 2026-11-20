//! The registry command: inspect and validate the concept registry.
//!
//! `registry list` prints the known concepts; `registry check` verifies that each concept
//! whose location names a real path still exists on disk, catching a registry that has
//! drifted from the code it indexes.

use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::cli::{RegistryArgs, RegistryCommand};
use crate::config::HarnessConfig;

/// One concept from the registry. Unlisted fields in the file are ignored.
#[derive(Debug, Deserialize)]
struct Concept {
    /// The concept's name.
    name: String,
    /// What kind of thing it is.
    kind: String,
    /// Where it lives, possibly annotated.
    location: String,
}

/// The parsed registry file.
#[derive(Debug, Default, Deserialize)]
struct Registry {
    /// The concepts, from the `[[concept]]` array-of-tables.
    #[serde(rename = "concept", default)]
    concepts: Vec<Concept>,
}

/// Dispatch the registry subcommand.
pub fn run(args: &RegistryArgs) -> Result<bool> {
    let config = HarnessConfig::load(&args.config)?;
    let registry = match load_registry(&config)? {
        Some(registry) => registry,
        None => {
            println!("concept registry is disabled in config");
            return Ok(true);
        }
    };
    match args.command {
        RegistryCommand::List => {
            list(&registry);
            Ok(true)
        }
        RegistryCommand::Check => check_locations(&registry),
    }
}

/// Load the registry, from a configured generator command if set, else the file; `None` disabled.
///
/// A generator command lets a repo produce the registry from an existing code index on demand,
/// rather than maintaining the TOML by hand. It fails closed: a command that errors propagates.
fn load_registry(config: &HarnessConfig) -> Result<Option<Registry>> {
    if let Some(command) = &config.workspace.registry_command {
        return Ok(Some(load_from_command(command)?));
    }
    // A repo may disable the registry (it indexes concepts elsewhere, or not at all).
    match config.workspace.registry_path() {
        Some(path) => Ok(Some(load(&path)?)),
        None => Ok(None),
    }
}

/// Load and parse the registry file.
fn load(path: &str) -> Result<Registry> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    let registry = toml::from_str(&text).with_context(|| format!("parsing {path}"))?;
    Ok(registry)
}

/// Run the configured generator command and parse its stdout as the registry TOML.
fn load_from_command(command: &str) -> Result<Registry> {
    let mut parts = command.split_whitespace();
    let program = parts.next().context("registry_command is empty")?;
    // Run directly (no shell), capturing stdout as the registry document.
    let output = std::process::Command::new(program)
        .args(parts)
        .output()
        .with_context(|| format!("running registry_command {command:?}"))?;
    if !output.status.success() {
        anyhow::bail!("registry_command {command:?} failed: {}", output.status);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let registry = toml::from_str(&text).with_context(|| format!("parsing output of {command:?}"))?;
    Ok(registry)
}

/// Print every concept with its kind and location.
fn list(registry: &Registry) {
    println!("Concepts ({})", registry.concepts.len());
    for concept in &registry.concepts {
        println!("  {:<18} {:<16} {}", concept.name, concept.kind, concept.location);
    }
}

/// Verify that each concept whose location names a real path still exists.
fn check_locations(registry: &Registry) -> Result<bool> {
    let mut missing = 0;
    for concept in &registry.concepts {
        // Only validate locations that name a concrete, present path.
        if let Some(path) = resolvable_path(&concept.location) {
            if !Path::new(&path).exists() {
                println!("MISSING  {} -> {}", concept.name, concept.location);
                missing += 1;
            }
        }
    }
    // Summarize the outcome.
    if missing == 0 {
        println!("registry check passed: all concrete locations exist");
    } else {
        println!("registry check failed: {missing} location(s) missing");
    }
    Ok(missing == 0)
}

/// Extract a checkable filesystem path from a location string, if it names one.
///
/// Returns `None` for planned, anchored, or non-path locations, which are not validated.
fn resolvable_path(location: &str) -> Option<String> {
    // Planned or doc-anchored locations are not concrete paths.
    if location.contains("planned") || location.contains('#') {
        return None;
    }
    // Take the leading token before any annotation.
    let token = location.split_whitespace().next().unwrap_or("");
    // A path token looks like a path: it has a separator or an extension.
    if token.contains('/') || token.contains('.') {
        Some(token.trim_end_matches('/').to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_a_concrete_path() {
        // A plain path is extracted and de-annotated.
        assert_eq!(resolvable_path("src/ (swe-harness crate)").as_deref(), Some("src"));
        assert_eq!(resolvable_path("rules/rules.toml").as_deref(), Some("rules/rules.toml"));
    }

    #[test]
    fn skips_planned_and_anchored() {
        // Planned and anchored locations are not validated.
        assert!(resolvable_path("DESIGN.md#9 (planned)").is_none());
    }

    #[test]
    fn generator_command_output_becomes_the_registry() {
        // A command that prints nothing yields an empty registry (the generator ran, no concepts).
        assert_eq!(load_from_command("true").unwrap().concepts.len(), 0);
    }

    #[test]
    fn generator_command_fails_closed() {
        // A command that exits non-zero, or cannot spawn, is an error, not a silent empty registry.
        assert!(load_from_command("false").is_err());
        assert!(load_from_command("this-registry-command-does-not-exist-xyz").is_err());
    }
}
