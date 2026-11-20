//! Orchestration of the deterministic checks.
//!
//! Walks the input paths, runs each check, attaches the effective tier to every
//! raw finding, and assembles a tiered report. Checks themselves are pure and
//! tier-agnostic; this module owns traversal, tier resolution, and the verdict.

pub mod dir_file_count;
pub mod emojis;
pub mod file_length;
pub mod module_blurb;
pub mod workspace;

use std::path::Path;

use anyhow::Result;
use serde::Serialize;
use walkdir::WalkDir;

use crate::cli::CheckArgs;
use crate::config::HarnessConfig;
use crate::lang::Language;
use crate::report;
use crate::rules::{RuleSet, Tier};

/// A violation as produced by a check, before a tier is attached.
pub struct RawFinding {
    /// The rule this violates.
    pub rule_id: &'static str,
    /// The 1-based line, when the violation is line-specific.
    pub line: Option<usize>,
    /// A human-readable description of the violation.
    pub message: String,
}

/// A violation with its resolved tier and location, ready to report.
#[derive(Debug, Serialize)]
pub struct Finding {
    /// The rule this violates.
    pub rule_id: String,
    /// The effective tier for this project.
    pub tier: String,
    /// Whether this finding fails the check.
    pub blocking: bool,
    /// The file the violation is in.
    pub path: String,
    /// The 1-based line, when known.
    pub line: Option<usize>,
    /// A human-readable description of the violation.
    pub message: String,
}

/// The outcome of a check run.
#[derive(Debug, Serialize)]
pub struct Report {
    /// Every finding, in traversal order.
    pub findings: Vec<Finding>,
    /// How many findings are blocking.
    pub blocking: usize,
    /// How many findings are flags.
    pub flagged: usize,
}

/// Run the deterministic checks over the configured paths and print the report.
///
/// Returns `Ok(true)` when there are no blocking findings, `Ok(false)` otherwise.
pub fn run(args: &CheckArgs) -> Result<bool> {
    // Load the project config and the canonical rule set (defaults if either is absent).
    let config = HarnessConfig::load(&args.config)?;
    let ruleset = RuleSet::load(&args.rules).unwrap_or_default();
    let mut findings: Vec<Finding> = Vec::new();

    // Walk each requested path, pruning ignored directories.
    for root in &args.paths {
        let walker = WalkDir::new(root)
            .into_iter()
            .filter_entry(|entry| !is_ignored(entry.path(), &config));
        for entry in walker {
            // Skip entries that could not be read.
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => continue,
            };
            let path = entry.path();
            if entry.file_type().is_dir() {
                // Directory-level check: too many sibling files.
                let raws = dir_file_count::check(path, &config);
                collect(&mut findings, path, raws, Tier::Flag, &config, &ruleset);
            } else if entry.file_type().is_file() {
                // Path-based check: transient files outside the workspace.
                let raws = workspace::check(path, &config);
                collect(&mut findings, path, raws, Tier::Block, &config, &ruleset);
                // Content checks: read as text, skipping binary or unreadable files.
                let content = match std::fs::read_to_string(path) {
                    Ok(content) => content,
                    Err(_) => continue,
                };
                collect(&mut findings, path, emojis::check(&content), Tier::Block, &config, &ruleset);
                collect(&mut findings, path, file_length::check(&content, &config), Tier::Flag, &config, &ruleset);
                // Language-aware check: the module blurb, when the language is known.
                if let Some(language) = Language::from_path(path) {
                    let raws = module_blurb::check(&content, language);
                    collect(&mut findings, path, raws, Tier::Block, &config, &ruleset);
                }
            }
        }
    }

    // Tally the findings and render the report.
    let blocking = findings.iter().filter(|finding| finding.blocking).count();
    let flagged = findings.iter().filter(|finding| finding.tier == "flag").count();
    let report = Report { findings, blocking, flagged };
    report::print(&report, args.format)?;
    Ok(report.blocking == 0)
}

/// Resolve each raw finding's tier and push it onto `out`, dropping disabled rules.
fn collect(
    out: &mut Vec<Finding>,
    path: &Path,
    raws: Vec<RawFinding>,
    fallback: Tier,
    config: &HarnessConfig,
    ruleset: &RuleSet,
) {
    for raw in raws {
        // The effective tier: config override, else canonical default, else the fallback.
        let tier = ruleset.effective_tier(raw.rule_id, config, fallback);
        // A rule turned off for this project produces no finding.
        if tier == Tier::Off {
            continue;
        }
        out.push(Finding {
            rule_id: raw.rule_id.to_string(),
            tier: tier.label().to_string(),
            blocking: tier.is_blocking(),
            path: path.display().to_string(),
            line: raw.line,
            message: raw.message,
        });
    }
}

/// Whether `path` is inside a directory the checks should not descend into.
fn is_ignored(path: &Path, config: &HarnessConfig) -> bool {
    // Build-output, VCS, and dependency directories are never checked.
    const IGNORED: &[&str] = &[
        ".git",
        "target",
        "node_modules",
        ".claude",
        "dist",
        "build",
        ".venv",
        "__pycache__",
        ".mypy_cache",
        ".pytest_cache",
    ];
    // Prune when any path component is an ignored directory name.
    for component in path.components() {
        if let Some(name) = component.as_os_str().to_str() {
            if IGNORED.contains(&name) {
                return true;
            }
        }
    }
    // Prune the transient workspace subdirectories.
    let workspace = &config.workspace.dir;
    let text = path.to_string_lossy();
    text.contains(&format!("{workspace}/scratch")) || text.contains(&format!("{workspace}/history"))
}
