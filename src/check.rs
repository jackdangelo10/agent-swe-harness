//! Orchestration of the deterministic checks.
//!
//! Gathers the source once, runs each check, attaches the effective tier to every raw
//! finding, applies `harness:allow` justifications to flag-tier findings, and assembles a
//! tiered report. Checks themselves are pure and tier-agnostic; this module owns tier
//! resolution, justification, and the verdict.

pub mod baseline;
pub mod briefs;
pub mod dir_file_count;
pub mod imports;
pub mod content;
pub mod pragma;
pub mod project;
pub mod secrets;
pub mod workspace;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Serialize;

use crate::cli::CheckArgs;
use crate::config::HarnessConfig;
use crate::commands::verify;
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
    let mut report = evaluate(&walk, &config, &ruleset);
    // Project check scripts run here, on `check`, not inside `evaluate`, so `score` does not
    // execute them. Their findings are appended and the tallies recomputed.
    report.findings.extend(project::script_check(&config));
    // `--changed` keeps only findings in the verification change set, so pre-existing violations
    // elsewhere do not mask it. The whole repo is still evaluated first, so cross-file checks
    // (override resolution, duplication, cycles) keep their full context.
    if args.changed {
        retain_changed(&mut report, &config);
    }
    report.blocking = report.findings.iter().filter(|finding| finding.blocking).count();
    report.flagged = report.findings.iter().filter(|finding| finding.tier == "flag").count();
    // Parity mode reports the script's hits the harness misses, instead of the gate.
    if let Some(command) = &args.parity {
        return parity(command, &report);
    }
    report::print(&report, args.scan.format)?;
    Ok(report.blocking == 0)
}

/// Drop every finding whose file is not in the verification change set.
///
/// Paths are canonicalized on both sides so an absolute ledger path and a relative scan path for
/// the same file compare equal; a change set that is empty leaves no findings.
fn retain_changed(report: &mut Report, config: &HarnessConfig) {
    let changed: HashSet<PathBuf> = verify::changed_files(&config.workspace.dir)
        .iter()
        .filter_map(|path| std::fs::canonicalize(path).ok())
        .collect();
    report
        .findings
        .retain(|finding| std::fs::canonicalize(&finding.path).map(|path| changed.contains(&path)).unwrap_or(false));
}

/// Compare a replaced checker script's hits against the harness's, reporting the gaps.
///
/// Returns `Ok(true)` only when the harness covers every `path:line` the script reports, so a
/// repo can confirm parity before retiring the script. The harness reporting more is expected.
fn parity(command: &str, report: &Report) -> Result<bool> {
    let script = script_hits(command);
    // The harness's own hits as (path, line) pairs.
    let harness: HashSet<(String, usize)> =
        report.findings.iter().filter_map(|f| f.line.map(|line| (normalize_path(&f.path), line))).collect();
    // The script's hits the harness does not also report are the gaps to close.
    let mut gaps: Vec<(String, usize)> = script.iter().filter(|hit| !harness.contains(hit)).cloned().collect();
    gaps.sort();
    println!(
        "parity: {} script hit(s), {} covered by the harness, {} gap(s)",
        script.len(),
        script.len() - gaps.len(),
        gaps.len()
    );
    for (path, line) in &gaps {
        println!("  GAP  {path}:{line} reported by the script but not the harness");
    }
    if gaps.is_empty() {
        println!("the harness covers every script hit; the script can be retired");
    }
    Ok(gaps.is_empty())
}

/// Run a checker command and collect its `path:line` hits, reporting a spawn failure.
fn script_hits(command: &str) -> HashSet<(String, usize)> {
    match run_diagnostics(command) {
        Ok(diagnostics) => {
            diagnostics.into_iter().map(|(path, line, _message)| (normalize_path(&path), line)).collect()
        }
        Err(error) => {
            eprintln!("swe-harness: parity {error}");
            HashSet::new()
        }
    }
}

/// Normalize a path for comparison: strip a leading `./`, forward slashes.
fn normalize_path(path: &str) -> String {
    path.strip_prefix("./").unwrap_or(path).replace('\\', "/")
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
    for located in content::duplication::check(&walk.files, config) {
        collect(&mut findings, &mut allowed, &located.path, vec![located.finding], Tier::Flag, config, ruleset, &no_allows);
    }

    // Cross-file check: undocumented functions/classes (resolves GDScript overrides across files).
    for located in content::function_docs::check(&walk.files) {
        collect(&mut findings, &mut allowed, &located.path, vec![located.finding], Tier::Block, config, ruleset, &no_allows);
    }

    // Plan-time gate: task briefs with unresolved ambiguities block clean implementation.
    // Skipped when the repo has disabled the briefs directory (it designs elsewhere).
    if let Some(briefs_dir) = config.workspace.briefs_dir() {
        for located in briefs::check(&briefs_dir) {
            collect(&mut findings, &mut allowed, &located.path, vec![located.finding], Tier::Flag, config, ruleset, &no_allows);
        }
    }

    // Whole-repo project checks that are not per-file: folder structure, and escape-hatch
    // scripts whose output becomes findings. Kept out of the per-file (edit-time) path.
    findings.extend(project::structure_check(&walk.dirs, config));

    // Whole-repo secret hygiene: sensitive patterns must be gitignored and never tracked.
    findings.extend(secrets::secrets_check(config));

    // Tally the findings into the report.
    let blocking = findings.iter().filter(|finding| finding.blocking).count();
    let flagged = findings.iter().filter(|finding| finding.tier == "flag").count();
    Report { findings, blocking, flagged, allowed }
}

/// Parse a `path:line[:col]: message` diagnostic line into (path, line, message).
///
/// Shared by the external linter layer and project check scripts. Returns `None` for a line
/// that does not look like a file diagnostic (no path-like token, or no line number).
pub fn parse_location(line: &str) -> Option<(String, usize, String)> {
    // Split into at most four segments: path, line, then column-or-message.
    let mut parts = line.splitn(4, ':');
    let path = parts.next()?.trim();
    if path.is_empty() || !(path.contains('/') || path.contains('.')) {
        return None;
    }
    let line_number: usize = parts.next()?.trim().parse().ok()?;
    let third = parts.next()?;
    let rest = parts.next();
    // When the third segment is a column number, the message is the fourth segment.
    let message = match (third.trim().parse::<usize>().ok(), rest) {
        (Some(_column), Some(message)) => message.trim().to_string(),
        _ => match rest {
            Some(rest) => format!("{}:{}", third.trim(), rest.trim()),
            None => third.trim().to_string(),
        },
    };
    let message = if message.is_empty() { "diagnostic".to_string() } else { message };
    Some((path.to_string(), line_number, message))
}

/// Run a command (split on whitespace, no shell) and parse its diagnostic lines.
///
/// Returns the `(path, line, message)` hits, or an error string when the command cannot be
/// spawned. Shared by the project check scripts and parity mode.
pub fn run_diagnostics(command: &str) -> Result<Vec<(String, usize, String)>, String> {
    let mut parts = command.split_whitespace();
    let program = parts.next().ok_or_else(|| "empty command".to_string())?;
    let args: Vec<&str> = parts.collect();
    let output = std::process::Command::new(program)
        .args(&args)
        .output()
        .map_err(|error| format!("could not run {command:?}: {error}"))?;
    // Collect diagnostics from both streams.
    let mut diagnostics = Vec::new();
    for stream in [&output.stdout, &output.stderr] {
        for line in String::from_utf8_lossy(stream).lines() {
            if let Some(hit) = parse_location(line) {
                diagnostics.push(hit);
            }
        }
    }
    Ok(diagnostics)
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
    collect(findings, allowed, path, content::emojis::check(&file.content), Tier::Block, config, ruleset, &allows);
    collect(findings, allowed, path, content::file_length::check(&file.content, config), Tier::Flag, config, ruleset, &allows);
    collect(findings, allowed, path, content::swallowed_errors::check(&file.content, file.language), Tier::Block, config, ruleset, &allows);
    collect(findings, allowed, path, content::filename_symbol::check(&file.content, file.language, &file.path.to_string_lossy()), Tier::Block, config, ruleset, &allows);
    collect(findings, allowed, path, content::private_access::check(&file.content, file.language), Tier::Flag, config, ruleset, &allows);
    if let Some(language) = file.language {
        collect(findings, allowed, path, content::module_blurb::check(&file.content, language), Tier::Block, config, ruleset, &allows);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A finding fixture at a path and line.
    fn finding(path: &str, line: usize) -> Finding {
        Finding {
            rule_id: "x".to_string(),
            tier: "flag".to_string(),
            blocking: false,
            path: path.to_string(),
            line: Some(line),
            message: String::new(),
        }
    }

    /// parse_location reads the column and bare-message forms and rejects non-diagnostics.
    #[test]
    fn parse_location_reads_diagnostic_forms() {
        assert_eq!(
            parse_location("src/a.rs:10:5: warning: unused"),
            Some(("src/a.rs".to_string(), 10, "warning: unused".to_string()))
        );
        assert_eq!(parse_location("src/a.rs:3: bad"), Some(("src/a.rs".to_string(), 3, "bad".to_string())));
        assert!(parse_location("Checking swe-harness v0.1.0").is_none());
        assert!(parse_location("no colon at all").is_none());
    }

    /// parity passes when the harness covers every script hit, and fails on a gap.
    #[test]
    fn parity_passes_when_harness_covers_the_script() {
        let report = Report { findings: vec![finding("src/a.rs", 3)], blocking: 0, flagged: 1, allowed: 0 };
        // The script hit is covered: parity passes.
        assert_eq!(parity("echo src/a.rs:3: bad", &report).unwrap(), true);
        // A script hit the harness lacks is a gap: parity fails.
        assert_eq!(parity("echo src/b.rs:9: bad", &report).unwrap(), false);
    }
}
