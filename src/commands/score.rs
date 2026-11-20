//! The scorecard: metrics that track harness health as a repository grows.
//!
//! Reuses the single source walk and the check evaluation, then adds structural metrics
//! (file sizes, directory fan-out) and workspace metrics (ADRs, briefs, concepts, glossary
//! entries), so `score` gives one glance at whether the harness is doing its job.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use serde::Serialize;

use crate::check;
use crate::cli::{OutputFormat, ScoreArgs};
use crate::config::HarnessConfig;
use crate::rules::RuleSet;
use crate::source::{self, Walk};

/// The computed scorecard.
#[derive(Debug, Serialize)]
pub struct Scorecard {
    /// Total readable files scanned.
    pub files: usize,
    /// File counts by language name (plus `unknown`).
    pub by_language: BTreeMap<String, usize>,
    /// Total lines across all files.
    pub total_lines: usize,
    /// The longest file's line count.
    pub max_file_lines: usize,
    /// The longest file's path.
    pub max_file: String,
    /// Mean lines per file, rounded.
    pub mean_file_lines: usize,
    /// Directories visited.
    pub directories: usize,
    /// The largest immediate file count in any directory.
    pub max_dir_files: usize,
    /// Finding counts by tier.
    pub blocking: usize,
    /// Flag findings.
    pub flagged: usize,
    /// Flag findings suppressed by justification.
    pub allowed: usize,
    /// Architecture decision records on file.
    pub adrs: usize,
    /// Task briefs on file.
    pub briefs: usize,
    /// Concepts in the registry.
    pub concepts: usize,
    /// Glossary entries on file.
    pub glossary_entries: usize,
}

/// Compute and print the scorecard for the configured paths.
pub fn run(args: &ScoreArgs) -> Result<bool> {
    // Load config and rules, then walk the source once.
    let config = HarnessConfig::load(&args.scan.config)?;
    let ruleset = RuleSet::load(&args.rules)?;
    let walk = source::gather(&args.scan.paths, &config);
    // Reuse the check evaluation for the finding counts.
    let report = check::evaluate(&walk, &config, &ruleset);
    // Assemble the card from structural and workspace metrics.
    let card = compute(&walk, &report, &config);
    print_card(&card, args.scan.format)?;
    Ok(true)
}

/// Build the scorecard from the walk, the check report, and the config.
fn compute(walk: &Walk, report: &check::Report, config: &HarnessConfig) -> Scorecard {
    let mut by_language: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_lines = 0;
    let mut max_file_lines = 0;
    let mut max_file = String::new();

    // Accumulate per-file metrics.
    for file in &walk.files {
        let lines = file.content.lines().count();
        total_lines += lines;
        // Track the longest file seen.
        if lines > max_file_lines {
            max_file_lines = lines;
            max_file = file.path.display().to_string();
        }
        // Count the file under its language, or `unknown`.
        let name = file.language.map(language_name).unwrap_or("unknown").to_string();
        *by_language.entry(name).or_insert(0) += 1;
    }

    // Largest immediate file count across directories.
    let max_dir_files = walk
        .dirs
        .iter()
        .map(|dir| immediate_file_count(dir))
        .max()
        .unwrap_or(0);

    let files = walk.files.len();
    let mean_file_lines = total_lines.checked_div(files).unwrap_or(0);
    let workspace = config.workspace.dir.as_str();
    let glossary = config.glossary.as_ref().map(|g| g.dir.as_str()).unwrap_or("docs/glossary");

    Scorecard {
        files,
        by_language,
        total_lines,
        max_file_lines,
        max_file,
        mean_file_lines,
        directories: walk.dirs.len(),
        max_dir_files,
        blocking: report.blocking,
        flagged: report.flagged,
        allowed: report.allowed,
        adrs: markdown_count(&format!("{workspace}/adr"), &["template"]),
        briefs: markdown_count(&format!("{workspace}/briefs"), &["_template"]),
        concepts: config.workspace.registry_path().map(|path| concept_count(&path)).unwrap_or(0),
        glossary_entries: markdown_count(glossary, &["readme"]),
    }
}

/// The display name for a language.
fn language_name(language: crate::lang::Language) -> &'static str {
    use crate::lang::Language;
    match language {
        Language::TypeScript => "typescript",
        Language::Python => "python",
        Language::Rust => "rust",
        Language::Go => "go",
        Language::GdScript => "gdscript",
    }
}

/// Count immediate child files of a directory.
fn immediate_file_count(dir: &Path) -> usize {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().map(|kind| kind.is_file()).unwrap_or(false))
            .count(),
        Err(_) => 0,
    }
}

/// Count Markdown files in `dir` whose lowercased name contains none of `exclude`.
fn markdown_count(dir: &str, exclude: &[&str]) -> usize {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return 0,
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            name.ends_with(".md") && !exclude.iter().any(|needle| name.contains(needle))
        })
        .count()
}

/// Count `[[concept]]` entries in a registry file.
fn concept_count(path: &str) -> usize {
    match std::fs::read_to_string(path) {
        Ok(text) => text.matches("[[concept]]").count(),
        Err(_) => 0,
    }
}

/// Print the scorecard as text or JSON.
fn print_card(card: &Scorecard, format: OutputFormat) -> Result<()> {
    match format {
        OutputFormat::Json => {
            let json = serde_json::to_string_pretty(card)?;
            println!("{json}");
        }
        OutputFormat::Text => print_text(card),
    }
    Ok(())
}

/// Render the scorecard as aligned, human-readable text.
fn print_text(card: &Scorecard) {
    println!("Scorecard");
    println!("  files            {}", card.files);
    // Language breakdown, one per line.
    for (language, count) in &card.by_language {
        println!("    {language:<12} {count}");
    }
    println!("  total lines      {}", card.total_lines);
    println!("  mean file lines  {}", card.mean_file_lines);
    println!("  longest file     {} ({} lines)", card.max_file, card.max_file_lines);
    println!("  directories      {}", card.directories);
    println!("  max dir files    {}", card.max_dir_files);
    println!("  findings         {} blocking, {} flagged, {} allowed", card.blocking, card.flagged, card.allowed);
    println!("  workspace        {} ADRs, {} briefs, {} concepts, {} glossary", card.adrs, card.briefs, card.concepts, card.glossary_entries);
}
