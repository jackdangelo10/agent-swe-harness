//! Orchestration of the deterministic checks.
//!
//! Gathers the source once, runs each check, attaches the effective tier to every raw
//! finding, applies `harness:allow` justifications to flag-tier findings, and assembles a
//! tiered report. Checks themselves are pure and tier-agnostic; this module owns tier
//! resolution, justification, and the verdict.

pub mod baseline;
pub mod briefs;
pub mod dir_file_count;
pub mod duplication;
pub mod emojis;
pub mod file_length;
pub mod imports;
pub mod module_blurb;
pub mod pragma;
pub mod project;
pub mod swallowed_errors;
pub mod workspace;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Serialize;

use crate::cli::CheckArgs;
use crate::config::HarnessConfig;
use crate::report;
use crate::rules::{RuleSet, Tier};
use crate::source;

/// A violation as produced by a check, before a tier is attached.
pub struct RawFinding {
    /// The rule this violates.
    pub rule_id: &'static str,
    /// The 1-based line, when the violation is line-specific.
    pub line: Option<usize>,
    /// A human-readable description of the violation.
    pub message: String,
}

/// A raw finding bound to the file it belongs to, used by whole-repo checks that are not
/// tied to the per-file loop (import cycles, brief ambiguities).
pub struct Located {
    /// The file the finding is in.
    pub path: PathBuf,
    /// The violation.
    pub finding: RawFinding,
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
    /// Every reported finding, in traversal order.
    pub findings: Vec<Finding>,
    /// How many findings are blocking.
    pub blocking: usize,
    /// How many findings are flags.
    pub flagged: usize,
    /// How many flag findings were suppressed by a justification.
    pub allowed: usize,
}

/// Run the deterministic checks over the configured paths and print the report.
///
/// Returns `Ok(true)` when there are no blocking findings, `Ok(false)` otherwise.
pub fn run(args: &CheckArgs) -> Result<bool> {
    // Load the project config and the canonical rule set (defaults if either is absent).
    let config = HarnessConfig::load(&args.scan.config)?;
    let ruleset = RuleSet::load(&args.rules)?;
    // Gather the source once, evaluate it, and render the report.
    let walk = source::gather(&args.scan.paths, &config);
    let report = evaluate(&walk, &config, &ruleset);
    report::print(&report, args.scan.format)?;
    Ok(report.blocking == 0)
}

/// Evaluate a gathered source tree, applying the ratchet baseline to the raw findings.
///
/// Shared by `check` (which prints it) and `score` (which summarizes it). The baseline
/// grandfathers known hits in existing files; `evaluate_raw` is the un-grandfathered form
/// that `baseline update` uses to recompute the counts.
pub fn evaluate(walk: &source::Walk, config: &HarnessConfig, ruleset: &RuleSet) -> Report {
    baseline::apply(evaluate_raw(walk, config, ruleset), config, ruleset)
}

/// Evaluate a gathered source tree against the rule set, returning the raw tiered report.
pub fn evaluate_raw(walk: &source::Walk, config: &HarnessConfig, ruleset: &RuleSet) -> Report {
    let mut findings: Vec<Finding> = Vec::new();
    let mut allowed: usize = 0;
    let no_allows: HashSet<&str> = HashSet::new();

    // Per-file checks, with this file's justifications applied to flag findings.
    for file in &walk.files {
        evaluate_file(file, config, ruleset, &mut findings, &mut allowed);
    }

    // Directory-level checks.
    for dir in &walk.dirs {
        collect(&mut findings, &mut allowed, dir, dir_file_count::check(dir, config), Tier::Flag, config, ruleset, &no_allows);
    }

    // Cross-file checks: import cycles, reported on each file in the cycle.
    for located in imports::check(&walk.files) {
        collect(&mut findings, &mut allowed, &located.path, vec![located.finding], Tier::Block, config, ruleset, &no_allows);
    }

    // Cross-file check: duplicated logic (the law of 3), reported per duplicated region.
    for located in duplication::check(&walk.files, config) {
        collect(&mut findings, &mut allowed, &located.path, vec![located.finding], Tier::Flag, config, ruleset, &no_allows);
    }

    // Plan-time gate: task briefs with unresolved ambiguities block clean implementation.
    // Skipped when the repo has disabled the briefs directory (it designs elsewhere).
    if let Some(briefs_dir) = config.workspace.briefs_dir() {
        for located in briefs::check(&briefs_dir) {
            collect(&mut findings, &mut allowed, &located.path, vec![located.finding], Tier::Flag, config, ruleset, &no_allows);
        }
    }


    // Tally the findings into the report.
    let blocking = findings.iter().filter(|finding| finding.blocking).count();
    let flagged = findings.iter().filter(|finding| finding.tier == "flag").count();
    Report { findings, blocking, flagged, allowed }
}

/// Evaluate a single file against the per-file checks, returning its tiered report.
///
/// Used by the PostToolUse hook to check only the file Claude just edited, so edit-time
/// feedback stays fast and scoped. Cross-file checks (imports, briefs, directory fan-out)
/// are deliberately excluded here; they belong to a full `evaluate`.
pub fn evaluate_single(file: &source::SourceFile, config: &HarnessConfig, ruleset: &RuleSet) -> Report {
    let mut findings: Vec<Finding> = Vec::new();
    let mut allowed: usize = 0;
    // Run the per-file checks over just this file.
    evaluate_file(file, config, ruleset, &mut findings, &mut allowed);
    // Tally into a report, mirroring `evaluate`.
    let blocking = findings.iter().filter(|finding| finding.blocking).count();
    let flagged = findings.iter().filter(|finding| finding.tier == "flag").count();
    Report { findings, blocking, flagged, allowed }
}

/// Run every per-file check over one file, appending findings and counting allowances.
///
/// Shared by the whole-tree `evaluate` loop and the single-file `evaluate_single`, so the
/// set of per-file checks has exactly one definition.
fn evaluate_file(
    file: &source::SourceFile,
    config: &HarnessConfig,
    ruleset: &RuleSet,
    findings: &mut Vec<Finding>,
    allowed: &mut usize,
) {
    // This file's justification pragmas, applied to its flag-tier findings.
    let allows = pragma::allowed_rules(&file.content);
    let path = file.path.as_path();
    // Each check runs with its default tier; config may override it in `collect`.
    collect(findings, allowed, path, workspace::check(path, config), Tier::Block, config, ruleset, &allows);
    collect(findings, allowed, path, emojis::check(&file.content), Tier::Block, config, ruleset, &allows);
    collect(findings, allowed, path, file_length::check(&file.content, config), Tier::Flag, config, ruleset, &allows);
    collect(findings, allowed, path, swallowed_errors::check(&file.content, file.language), Tier::Block, config, ruleset, &allows);
    if let Some(language) = file.language {
        collect(findings, allowed, path, module_blurb::check(&file.content, language), Tier::Block, config, ruleset, &allows);
    }
    // Project-defined checks (banned patterns, path-scoped rules) carry their own tier and
    // handle their own pragma suppression, so they are appended directly.
    findings.extend(project::check_file(file, config));
}

/// Resolve each raw finding's tier, apply justifications, and push survivors onto `out`.
#[allow(clippy::too_many_arguments)]
fn collect(
    out: &mut Vec<Finding>,
    allowed: &mut usize,
    path: &Path,
    raws: Vec<RawFinding>,
    fallback: Tier,
    config: &HarnessConfig,
    ruleset: &RuleSet,
    allows: &HashSet<&str>,
) {
    for raw in raws {
        // The effective tier: config override, else canonical default, else the fallback.
        let tier = ruleset.effective_tier(raw.rule_id, config, fallback);
        // A rule turned off for this project produces no finding.
        if tier == Tier::Off {
            continue;
        }
        // A flag with a recorded justification is suppressed and counted as allowed.
        if tier == Tier::Flag && allows.contains(raw.rule_id) {
            *allowed += 1;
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
