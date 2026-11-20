//! External linter integration: the tool-backed flag layer.
//!
//! Runs the installed linters for the languages present in the repo (type checkers and
//! static analyzers), parses their `path:line[:col]: message` output into flag-tier
//! findings, and skips any tool that is absent or whose project marker is missing. This is
//! kept separate from `check` so the deterministic, always-available gate stays fast and
//! free of external dependencies.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use anyhow::Result;

use crate::check::{Finding, Report};
use crate::cli::LintArgs;
use crate::config::HarnessConfig;
use crate::lang::Language;
use crate::report;
use crate::source;

/// What must be present for a linter to run.
enum Marker {
    /// A project marker file must exist, such as `Cargo.toml`.
    File(&'static str),
    /// Files of this language must be present in the walk.
    Lang(Language),
}

/// One external linter: how to invoke it and what gates it.
struct Linter {
    /// The tool and finding label.
    name: &'static str,
    /// The executable to run.
    bin: &'static str,
    /// The arguments passed to the executable.
    args: &'static [&'static str],
    /// What must be present for the tool to run.
    marker: Marker,
}

/// The linters the harness knows how to drive.
const LINTERS: &[Linter] = &[
    Linter { name: "clippy", bin: "cargo", args: &["clippy", "--quiet", "--message-format=short"], marker: Marker::File("Cargo.toml") },
    Linter { name: "tsc", bin: "tsc", args: &["--noEmit", "--pretty", "false"], marker: Marker::File("tsconfig.json") },
    Linter { name: "mypy", bin: "mypy", args: &["."], marker: Marker::Lang(Language::Python) },
    Linter { name: "ruff", bin: "ruff", args: &["check", "."], marker: Marker::Lang(Language::Python) },
    Linter { name: "go-vet", bin: "go", args: &["vet", "./..."], marker: Marker::File("go.mod") },
    Linter { name: "gdlint", bin: "gdlint", args: &["."], marker: Marker::Lang(Language::GdScript) },
];

/// Run the applicable linters and report their findings.
pub fn run(args: &LintArgs) -> Result<bool> {
    let config = HarnessConfig::load(&args.scan.config)?;
    // Determine which languages are present, to gate language-marked linters.
    let walk = source::gather(&args.scan.paths, &config);
    let present: BTreeSet<Language> = walk.files.iter().filter_map(|file| file.language).collect();

    let mut findings: Vec<Finding> = Vec::new();
    let mut ran: Vec<&str> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    // Try each known linter, gated by its marker and availability.
    for linter in LINTERS {
        if !marker_satisfied(&linter.marker, &present) {
            continue;
        }
        match run_linter(linter) {
            Outcome::Ran(mut tool_findings) => {
                ran.push(linter.name);
                findings.append(&mut tool_findings);
            }
            Outcome::NotInstalled => skipped.push(format!("{} (not installed)", linter.name)),
            Outcome::Failed(reason) => skipped.push(format!("{} ({reason})", linter.name)),
        }
    }

    // Report which tools ran and which were skipped, then the findings themselves.
    eprintln!("linters run: {}", if ran.is_empty() { "none".to_string() } else { ran.join(", ") });
    if !skipped.is_empty() {
        eprintln!("linters skipped: {}", skipped.join(", "));
    }
    // External lint findings are flags: informative, never blocking.
    let flagged = findings.len();
    let report = Report { findings, blocking: 0, flagged, allowed: 0 };
    report::print(&report, args.scan.format)?;
    Ok(true)
}

/// Whether a linter's marker is satisfied in the current repo.
fn marker_satisfied(marker: &Marker, present: &BTreeSet<Language>) -> bool {
    match marker {
        Marker::File(name) => Path::new(name).exists(),
        Marker::Lang(language) => present.contains(language),
    }
}

/// The result of attempting to run a linter.
enum Outcome {
    /// The tool ran and produced these findings.
    Ran(Vec<Finding>),
    /// The tool is not installed.
    NotInstalled,
    /// The tool could not be run for another reason.
    Failed(String),
}

/// Run one linter and parse its output into findings.
fn run_linter(linter: &Linter) -> Outcome {
    // Spawn the tool, capturing both streams.
    let output = match Command::new(linter.bin).args(linter.args).output() {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Outcome::NotInstalled,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    // Linters report diagnostics on stdout or stderr; scan both.
    let mut findings = Vec::new();
    for stream in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(stream);
        for line in text.lines() {
            if let Some(finding) = parse_line(line, linter.name) {
                findings.push(finding);
            }
        }
    }
    Outcome::Ran(findings)
}

/// Parse a `path:line[:col]: message` diagnostic line into a finding.
///
/// Returns `None` for lines that do not match the shape, which are tool chatter.
fn parse_line(line: &str, tool: &str) -> Option<Finding> {
    // Split into at most four segments: path, line, and then col-or-message.
    let mut parts = line.splitn(4, ':');
    let path = parts.next()?.trim();
    let line_number: usize = parts.next()?.trim().parse().ok()?;
    let third = parts.next()?;
    let rest = parts.next();
    // When the third segment is a column number, the message is the fourth segment.
    let (message, _column) = match (third.trim().parse::<usize>().ok(), rest) {
        (Some(col), Some(message)) => (message.trim().to_string(), Some(col)),
        _ => (collect_message(third, rest), None),
    };
    // Ignore lines whose path does not look like a file.
    if path.is_empty() || !path.contains('.') {
        return None;
    }
    Some(Finding {
        rule_id: tool.to_string(),
        tier: "flag".to_string(),
        blocking: false,
        path: path.to_string(),
        line: Some(line_number),
        message: if message.is_empty() { "diagnostic".to_string() } else { message },
    })
}

/// Rejoin the message when the third segment was not a column number.
fn collect_message(third: &str, rest: Option<&str>) -> String {
    match rest {
        Some(rest) => format!("{}:{}", third.trim(), rest.trim()),
        None => third.trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_diagnostic_with_column() {
        // A clippy short-format line parses into a located finding.
        let finding = parse_line("src/main.rs:10:5: warning: unused variable", "clippy").unwrap();
        assert_eq!(finding.line, Some(10));
        assert_eq!(finding.path, "src/main.rs");
    }

    #[test]
    fn ignores_non_diagnostic_lines() {
        // Tool chatter without a file:line shape is skipped.
        assert!(parse_line("Checking swe-harness v0.1.0", "clippy").is_none());
    }
}
