//! The init command: scaffold the harness into a target repository.
//!
//! Writes the config, canonical rule set, workspace conventions, reviewer, and generated
//! agent docs into a directory, without clobbering anything already there. The templates
//! are embedded in the binary, so init needs no files from the harness source tree.

use std::path::Path;

use anyhow::{Context, Result};

use crate::cli::InitArgs;
use crate::config::HarnessConfig;
use crate::rules::{compile, RuleSet};

/// The canonical rule set, embedded at build time.
const RULES: &str = include_str!("../../rules/rules.toml");
/// The default project config, embedded at build time.
const CONFIG: &str = include_str!("../../harness.config.toml");
/// The workspace guide, embedded at build time.
const WORKSPACE_README: &str = include_str!("../../ai_workspace/README.md");
/// The ADR template, embedded at build time.
const ADR_TEMPLATE: &str = include_str!("../../ai_workspace/adr/0000-template.md");
/// The brief template, embedded at build time.
const BRIEF_TEMPLATE: &str = include_str!("../../ai_workspace/briefs/_template.md");
/// The glossary guide, embedded at build time.
const GLOSSARY_README: &str = include_str!("../../docs/glossary/README.md");
/// The agent-agnostic reviewer instructions, embedded at build time.
const REVIEWER: &str = include_str!("../../reviewer/REVIEW.md");

/// A fresh, empty concept registry for a new repo.
const REGISTRY_SEED: &str = "\
# concepts.toml
#
# The concept registry: a living index of this repo's core abstractions and where each
# lives. Consult it before introducing a new class, type, or paradigm.
#   exact match  -> reuse the existing concept
#   clear gap    -> a new concept is warranted
#   near-match   -> ambiguous; forward to the user, do not guess
# Fields: name, kind, location, purpose, implementers (optional), invariants (optional).

schema = 1
";

/// Scaffold the harness into the target directory.
pub fn run(args: &InitArgs) -> Result<bool> {
    let base = &args.dir;
    // Write every static template, skipping anything already present.
    let templates: &[(&str, &str)] = &[
        ("harness.config.toml", CONFIG),
        ("rules/rules.toml", RULES),
        ("ai_workspace/README.md", WORKSPACE_README),
        ("ai_workspace/adr/0000-template.md", ADR_TEMPLATE),
        ("ai_workspace/briefs/_template.md", BRIEF_TEMPLATE),
        ("ai_workspace/registry/concepts.toml", REGISTRY_SEED),
        ("docs/glossary/README.md", GLOSSARY_README),
        ("reviewer/REVIEW.md", REVIEWER),
    ];
    for (relative, content) in templates {
        write_if_absent(base, relative, content)?;
    }

    // Ensure the transient workspace directories exist.
    for dir in ["ai_workspace/scratch", "ai_workspace/history"] {
        std::fs::create_dir_all(base.join(dir)).with_context(|| format!("creating {dir}"))?;
    }

    // Generate the agent docs from the just-written rule set and default config.
    let ruleset: RuleSet = toml::from_str(RULES).context("parsing embedded rules")?;
    let config = HarnessConfig::default();
    for (name, content) in compile::documents(&ruleset, &config) {
        write_if_absent(base, name, &content)?;
    }

    // Point the user at the next steps.
    println!();
    println!("harness initialized in {}", base.display());
    println!("next:");
    println!("  - gitignore 'ai_workspace/scratch/' and 'ai_workspace/history/' (keep the rest)");
    println!("  - run 'swe-harness check .' to see the gate, 'swe-harness score .' for metrics");
    println!("  - install the git hook from the harness adapters/git/ to block on commit");
    Ok(true)
}

/// Write `content` to `base/relative`, creating parents, unless the file already exists.
fn write_if_absent(base: &Path, relative: &str, content: &str) -> Result<()> {
    let path = base.join(relative);
    // Never clobber an existing file; report it as skipped.
    if path.exists() {
        println!("  skip   {relative} (exists)");
        return Ok(());
    }
    // Create the parent directory, then write the file.
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
    println!("  write  {relative}");
    Ok(())
}
