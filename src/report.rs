//! Rendering of a check report to the terminal or as JSON.

use anyhow::Result;

use crate::check::Report;
use crate::cli::OutputFormat;

/// Print `report` in the requested format.
pub fn print(report: &Report, format: OutputFormat) -> Result<()> {
    // Choose the renderer for the requested format.
    match format {
        OutputFormat::Json => {
            // Serialize the whole report as pretty JSON.
            let json = serde_json::to_string_pretty(report)?;
            println!("{json}");
        }
        OutputFormat::Text => print_text(report),
    }
    Ok(())
}

/// Render a report as human-readable text: one block per finding, then a summary.
fn print_text(report: &Report) {
    // Print each finding with its tier, location, rule id, and message.
    for finding in &report.findings {
        let location = match finding.line {
            Some(line) => format!("{}:{}", finding.path, line),
            None => finding.path.clone(),
        };
        println!("[{}] {} ({})", finding.tier, location, finding.rule_id);
        println!("    {}", finding.message);
    }
    // Print the summary line and the pass/fail verdict.
    println!();
    println!(
        "{} blocking, {} flagged, {} total ({} allowed by justification)",
        report.blocking,
        report.flagged,
        report.findings.len(),
        report.allowed
    );
    if report.blocking == 0 {
        println!("check passed");
    } else {
        println!("check failed: blocking findings must be fixed");
    }
}
