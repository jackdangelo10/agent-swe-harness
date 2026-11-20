//! The plan command: author task briefs and report their ambiguity state.
//!
//! `plan new <slug>` scaffolds a dated brief from the template; `plan status` lists briefs
//! and whether each still has an open ambiguity. The edit-time gate (`check::briefs`) is
//! what actually flags open ambiguities; this command is the authoring and reporting side.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};

use crate::cli::{PlanArgs, PlanCommand};
use crate::config::HarnessConfig;

/// A minimal brief used when no template file is present.
const FALLBACK_TEMPLATE: &str = "\
# Brief: <task>

Date: YYYY-MM-DD
Status: open

## Understanding

## Ambiguities

- [ ] <question> — options: A / B. Recommendation: <one>.

## Options and tradeoffs

## Chosen approach

## Affected concepts

## Dependencies
";

/// Dispatch the plan subcommand.
pub fn run(args: &PlanArgs) -> Result<bool> {
    let config = HarnessConfig::load(&args.config)?;
    let workspace = config.workspace.dir.clone();
    match &args.command {
        PlanCommand::New(new_args) => new_brief(&workspace, &new_args.slug),
        PlanCommand::Status => status(&workspace),
    }
}

/// Create a dated brief from the template for the given slug.
fn new_brief(workspace: &str, slug: &str) -> Result<bool> {
    let date = today_ymd();
    let clean = sanitize(slug);
    // Compose the dated brief path.
    let dir = PathBuf::from(format!("{workspace}/briefs"));
    let path = dir.join(format!("{date}-{clean}.md"));
    // Refuse to clobber an existing brief.
    if path.exists() {
        bail!("brief already exists at {}", path.display());
    }
    // Load the template, falling back to a built-in one.
    let template_path = dir.join("_template.md");
    let template = std::fs::read_to_string(&template_path).unwrap_or_else(|_| FALLBACK_TEMPLATE.to_string());
    // Fill the title and date placeholders.
    let title = slug.trim();
    let body = template
        .replacen("<task>", title, 1)
        .replacen("YYYY-MM-DD", &date, 1);
    // Ensure the briefs directory exists, then write the brief.
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    std::fs::write(&path, body).with_context(|| format!("writing {}", path.display()))?;
    println!("created {}", path.display());
    println!("fill in Understanding and Ambiguities; clear every '- [ ]' before implementing.");
    Ok(true)
}

/// List briefs and report whether each has an open ambiguity.
fn status(workspace: &str) -> Result<bool> {
    let dir = format!("{workspace}/briefs");
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(_) => {
            println!("no briefs directory at {dir}");
            return Ok(true);
        }
    };
    // Collect brief paths, excluding the template.
    let mut briefs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| is_brief(path))
        .collect();
    briefs.sort();
    if briefs.is_empty() {
        println!("no briefs yet");
        return Ok(true);
    }
    // Report each brief's open-ambiguity state.
    println!("Briefs");
    for path in &briefs {
        let content = std::fs::read_to_string(path).unwrap_or_default();
        let open = content.lines().any(|line| line.trim_start().starts_with("- [ ]"));
        let state = if open { "OPEN ambiguities" } else { "clear" };
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        println!("  {state:<16} {name}");
    }
    Ok(true)
}

/// Whether a path is a real brief (Markdown, not the template).
fn is_brief(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_lowercase();
    name.ends_with(".md") && !name.contains("_template")
}

/// Turn free text into a filesystem-friendly slug: lowercase, dashed, collapsed.
fn sanitize(input: &str) -> String {
    // Map each character to a letter, digit, or dash.
    let dashed: String = input
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    // Collapse runs of dashes and trim them from the ends.
    let mut slug = String::with_capacity(dashed.len());
    let mut last_dash = false;
    for c in dashed.chars() {
        if c == '-' {
            if !last_dash {
                slug.push(c);
            }
            last_dash = true;
        } else {
            slug.push(c);
            last_dash = false;
        }
    }
    slug.trim_matches('-').to_string()
}

/// Today's date as `YYYY-MM-DD` in UTC, without a date-library dependency.
fn today_ymd() -> String {
    // Seconds since the Unix epoch, floored to whole days.
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = seconds.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Convert a count of days since the Unix epoch into a civil (year, month, day).
///
/// Howard Hinnant's well-known algorithm, valid across the full proleptic Gregorian range.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    // Shift the epoch to an era-aligned origin.
    let shifted = days + 719_468;
    let era = if shifted >= 0 { shifted } else { shifted - 146_096 } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year + if month <= 2 { 1 } else { 0 };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_a_title_into_a_slug() {
        // Spaces and punctuation collapse into single dashes.
        assert_eq!(sanitize("Phase 3: the Plan-time gate!"), "phase-3-the-plan-time-gate");
    }

    #[test]
    fn converts_a_known_epoch_day() {
        // Day 0 is 1970-01-01; day 19_000 is a known later date.
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
    }
}
