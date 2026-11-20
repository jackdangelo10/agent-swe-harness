//! Check: the ratchet baseline of grandfathered rule hits.
//!
//! An existing repo rarely satisfies every block-tier rule on adoption. The baseline records,
//! per rule and file, how many hits are grandfathered. The checker then grandfathers exactly
//! that many, fails when a file gains more (a regression), and fails when a file has fewer
//! than listed (so the count is forced down after a fix). New files are absent from the
//! baseline and held to the full rule. `swe-harness baseline update` rewrites the counts.

use std::collections::BTreeMap;

use crate::check::{Finding, Report};
use crate::config::HarnessConfig;
use crate::rules::{RuleSet, Tier};

/// Grandfathered hit counts keyed by (rule id, normalized file path).
type Counts = BTreeMap<(String, String), usize>;

/// The header written at the top of a generated baseline file.
const HEADER: &str = "\
# agent-swe-harness baseline - grandfathered rule hits that may only shrink.
# Each section is a rule; each line is `<path> <count>`. New and edited files are held to
# the full rule. Regenerate with: swe-harness baseline update
";

/// Apply the baseline to a report: grandfather known hits, fail regressions and stale counts.
///
/// With no baseline file, the report is returned unchanged. Otherwise a finding whose
/// (rule, path) is not listed passes through (full rule); a listed one is grandfathered while
/// its current count stays at or below the listed count, kept when the count exceeds it (a
/// regression), and replaced by a "stale" finding when the count has dropped below it.
pub fn apply(report: Report, config: &HarnessConfig, ruleset: &RuleSet) -> Report {
    let baseline = parse(&config.baseline_path().to_string_lossy());
    // With no baseline, every finding stands as-is.
    if baseline.is_empty() {
        return report;
    }
    // Tally the current findings per (rule, path).
    let current = counts(&report);
    let mut kept: Vec<Finding> = Vec::new();
    // Keep findings that are not grandfathered, or that exceed their grandfathered count.
    for finding in report.findings {
        let key = (finding.rule_id.clone(), normalize(&finding.path));
        match baseline.get(&key) {
            None => kept.push(finding),
            Some(&listed) if current.get(&key).copied().unwrap_or(0) > listed => kept.push(finding),
            Some(_) => {}
        }
    }
    // A file now under its listed count means the list is stale and must be lowered.
    for ((rule, path), &listed) in &baseline {
        let now = current.get(&(rule.clone(), path.clone())).copied().unwrap_or(0);
        if now < listed {
            if let Some(finding) = stale_finding(rule, path, listed, now, config, ruleset) {
                kept.push(finding);
            }
        }
    }
    // Recount the tallies after baseline application.
    let blocking = kept.iter().filter(|finding| finding.blocking).count();
    let flagged = kept.iter().filter(|finding| finding.tier == "flag").count();
    Report { findings: kept, blocking, flagged, allowed: report.allowed }
}

/// Count a report's findings per (rule, normalized path), for apply and for `update`.
pub fn counts(report: &Report) -> Counts {
    let mut counts = Counts::new();
    for finding in &report.findings {
        *counts.entry((finding.rule_id.clone(), normalize(&finding.path))).or_insert(0) += 1;
    }
    counts
}

/// Render the baseline file content from counts, grouped by rule, under the header.
pub fn render(counts: &Counts) -> String {
    let mut out = String::from(HEADER);
    let mut current_rule = String::new();
    // BTreeMap iterates sorted by key, so entries arrive grouped by rule.
    for ((rule, path), count) in counts {
        if *rule != current_rule {
            out.push_str(&format!("\n[{rule}]\n"));
            current_rule = rule.clone();
        }
        out.push_str(&format!("{path} {count}\n"));
    }
    out
}

/// Build the "baseline is stale" finding for a (rule, path) whose count has dropped.
fn stale_finding(
    rule: &str,
    path: &str,
    listed: usize,
    now: usize,
    config: &HarnessConfig,
    ruleset: &RuleSet,
) -> Option<Finding> {
    // Resolve the rule's effective tier; a disabled rule produces no stale finding.
    let tier = ruleset.effective_tier(rule, config, Tier::Flag);
    if tier == Tier::Off {
        return None;
    }
    Some(Finding {
        rule_id: rule.to_string(),
        tier: tier.label().to_string(),
        blocking: tier.is_blocking(),
        path: path.to_string(),
        line: None,
        message: format!(
            "baseline lists {listed} hit(s) but {now} remain; run 'swe-harness baseline update' to lower it"
        ),
    })
}

/// Parse the baseline file into counts, or an empty map when it is absent.
fn parse(path: &str) -> Counts {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Counts::new(),
        Err(error) => {
            eprintln!("swe-harness: could not read baseline {path}: {error}");
            return Counts::new();
        }
    };
    let mut counts = Counts::new();
    let mut rule = String::new();
    for line in text.lines() {
        let line = line.trim();
        // Skip blanks and comments.
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // A `[rule]` header opens a section.
        if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            rule = name.to_string();
            continue;
        }
        // A `path count` line records a grandfathered count under the current rule; a line
        // that does not parse, or that precedes any section, is reported rather than dropped.
        match parse_entry(line) {
            Some((path, count)) if !rule.is_empty() => {
                counts.insert((rule.clone(), normalize(path)), count);
            }
            _ => eprintln!("swe-harness: ignoring malformed baseline line: {line:?}"),
        }
    }
    counts
}

/// Parse a `path count` baseline line into its path and count.
fn parse_entry(line: &str) -> Option<(&str, usize)> {
    let (path, count) = line.rsplit_once(' ')?;
    let count = count.trim().parse::<usize>().ok()?;
    Some((path.trim(), count))
}

/// Normalize a path for stable comparison between findings and the baseline.
fn normalize(path: &str) -> String {
    path.strip_prefix("./").unwrap_or(path).replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A finding fixture at block tier for a rule and path.
    fn finding(rule: &str, path: &str) -> Finding {
        Finding {
            rule_id: rule.to_string(),
            tier: "block".to_string(),
            blocking: true,
            path: path.to_string(),
            line: Some(1),
            message: String::new(),
        }
    }

    /// A report over the given findings.
    fn report(findings: Vec<Finding>) -> Report {
        let blocking = findings.iter().filter(|f| f.blocking).count();
        Report { findings, blocking, flagged: 0, allowed: 0 }
    }

    /// A config whose baseline path points at a temp file.
    fn config_with(path: &str) -> HarnessConfig {
        let mut config = HarnessConfig::default();
        config.baseline.path = path.to_string();
        config
    }

    /// Rendering then parsing a set of counts round-trips.
    #[test]
    fn render_and_parse_round_trip() {
        let mut counts = Counts::new();
        counts.insert(("typing".to_string(), "src/a.gd".to_string()), 3);
        counts.insert(("typing".to_string(), "src/b.gd".to_string()), 1);
        let text = render(&counts);
        // Write to a temp file and parse it back.
        let path = std::env::temp_dir().join(format!("swe-baseline-{}", std::process::id()));
        std::fs::write(&path, text).expect("write");
        let parsed = parse(path.to_str().unwrap());
        assert_eq!(parsed, counts);
        let _ = std::fs::remove_file(&path);
    }

    /// Grandfathered hits are suppressed; a regression keeps the findings; a drop goes stale.
    #[test]
    fn baseline_grandfathers_ratchets_and_catches_regressions() {
        let dir = std::env::temp_dir().join(format!("swe-baseline-apply-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let baseline = dir.join("baseline");
        // typing: src/a.gd grandfathers 2 hits; src/b.gd grandfathers 1.
        std::fs::write(&baseline, "[typing]\nsrc/a.gd 2\nsrc/b.gd 1\n").expect("seed");
        let config = config_with(baseline.to_str().unwrap());
        let ruleset = RuleSet::default();

        // Exactly the grandfathered count on a.gd (2) is suppressed; b.gd has 0 now (stale).
        let input = report(vec![finding("typing", "src/a.gd"), finding("typing", "src/a.gd")]);
        let out = apply(input, &config, &ruleset);
        // a.gd's two hits are grandfathered away; b.gd's missing hit becomes one stale finding.
        assert_eq!(out.findings.len(), 1);
        assert!(out.findings[0].message.contains("baseline lists 1"));

        // A regression on a.gd (3 > 2) keeps the findings and fails.
        let regressed = report(vec![
            finding("typing", "src/a.gd"),
            finding("typing", "src/a.gd"),
            finding("typing", "src/a.gd"),
            finding("typing", "src/b.gd"),
        ]);
        let out = apply(regressed, &config, &ruleset);
        // a.gd regressed (kept), b.gd now matches its count of 1 (grandfathered).
        assert!(out.findings.iter().any(|f| f.path == "src/a.gd"));
        assert!(!out.findings.iter().any(|f| f.path == "src/b.gd"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// normalize strips a leading `./` and converts backslashes to forward slashes.
    #[test]
    fn normalize_strips_dot_slash_and_backslashes() {
        assert_eq!(normalize("./src/a.rs"), "src/a.rs");
        assert_eq!(normalize("src\\b.rs"), "src/b.rs");
        assert_eq!(normalize("src/c.rs"), "src/c.rs");
    }

    /// A stale finding takes the rule's effective tier, and a disabled rule yields none.
    #[test]
    fn stale_finding_uses_rule_tier_and_skips_disabled() {
        let ruleset = RuleSet::default();
        // With no rule set or override, the fallback tier is flag (non-blocking).
        let finding = stale_finding("typing", "src/a.gd", 2, 1, &HarnessConfig::default(), &ruleset)
            .expect("a stale finding");
        assert_eq!(finding.tier, "flag");
        assert!(!finding.blocking);
        // A rule turned off for the project produces no stale finding.
        let mut off = HarnessConfig::default();
        off.rules.insert(
            "typing".to_string(),
            crate::config::RuleSettings { tier: Some(Tier::Off), ..Default::default() },
        );
        assert!(stale_finding("typing", "src/a.gd", 2, 1, &off, &ruleset).is_none());
    }

    /// parse keeps valid lines and skips malformed ones (reported to stderr).
    #[test]
    fn parse_skips_malformed_lines() {
        let path = std::env::temp_dir().join(format!("swe-baseline-bad-{}", std::process::id()));
        std::fs::write(&path, "[typing]\nsrc/ok.rs 2\nnot-a-valid-line\nsrc/bad.rs notanumber\n")
            .expect("write");
        let parsed = parse(path.to_str().unwrap());
        // Only the one valid `path count` line survives.
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed.get(&("typing".to_string(), "src/ok.rs".to_string())), Some(&2));
        let _ = std::fs::remove_file(&path);
    }

    /// A finding on a file absent from the baseline is held to the full rule.
    #[test]
    fn new_files_are_held_to_the_full_rule() {
        let dir = std::env::temp_dir().join(format!("swe-baseline-new-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let baseline = dir.join("baseline");
        std::fs::write(&baseline, "[typing]\nsrc/old.gd 1\n").expect("seed");
        let config = config_with(baseline.to_str().unwrap());
        let ruleset = RuleSet::default();
        // old.gd matches its count (grandfathered); new.gd is not listed, so it fails.
        let input = report(vec![finding("typing", "src/old.gd"), finding("typing", "src/new.gd")]);
        let out = apply(input, &config, &ruleset);
        assert_eq!(out.findings.len(), 1);
        assert_eq!(out.findings[0].path, "src/new.gd");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
