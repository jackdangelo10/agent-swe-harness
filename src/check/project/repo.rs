//! Whole-repo project checks: folder structure (required files and headings) and escape-hatch
//! scripts. These run once per `check`, not in the per-file (edit-time) path.

use std::path::{Path, PathBuf};

use crate::check::Finding;
use crate::config::{HarnessConfig, StructureRule};
use crate::rules::Tier;

use super::{matches_path, normalize};

/// Check folder-structure rules: a matching directory must contain its required files, and each
/// named file must contain its required headings.
pub fn structure_check(dirs: &[PathBuf], config: &HarnessConfig) -> Vec<Finding> {
    let mut findings = Vec::new();
    for rule in &config.check.structure {
        if rule.tier == Tier::Off {
            continue;
        }
        let rule_id = rule.id.as_deref().unwrap_or("structure");
        for dir in dirs {
            let dir_path = normalize(&dir.display().to_string());
            // Only directories the rule's `dir` glob names are checked.
            if !matches_path(&rule.dir, &dir_path) {
                continue;
            }
            check_requires(&mut findings, rule, rule_id, dir, &dir_path);
            check_headings(&mut findings, rule, rule_id, dir, &dir_path);
        }
    }
    findings
}

/// Flag each required glob a matching directory has no immediate child file for.
fn check_requires(out: &mut Vec<Finding>, rule: &StructureRule, rule_id: &str, dir: &Path, dir_path: &str) {
    if rule.requires.is_empty() {
        return;
    }
    // Read the directory's child files once; an unreadable directory is reported and skipped.
    let children = match child_files(dir) {
        Some(children) => children,
        None => return,
    };
    for required in &rule.requires {
        if !children.iter().any(|name| crate::glob::matches(required, name)) {
            let message = format!("directory is missing a required file matching {required:?}");
            out.push(structure_finding(rule, rule_id, dir_path, message));
        }
    }
}

/// Flag a required file that is missing, or that lacks a required heading.
fn check_headings(out: &mut Vec<Finding>, rule: &StructureRule, rule_id: &str, dir: &Path, dir_path: &str) {
    for (filename, headings) in &rule.headings {
        // An absent or unreadable file is itself a violation for its headings.
        let content = match std::fs::read_to_string(dir.join(filename)) {
            Ok(content) => content,
            Err(_) => {
                let message = format!("missing or unreadable required file {filename:?}");
                out.push(structure_finding(rule, rule_id, dir_path, message));
                continue;
            }
        };
        for heading in headings {
            if !content.lines().any(|line| line.trim().contains(heading.as_str())) {
                let message = format!("{filename} is missing the required heading {heading:?}");
                out.push(structure_finding(rule, rule_id, dir_path, message));
            }
        }
    }
}

/// Build a structure finding at the directory, using the rule's reason when set.
fn structure_finding(rule: &StructureRule, rule_id: &str, dir_path: &str, default_message: String) -> Finding {
    let message = if rule.reason.is_empty() { default_message } else { rule.reason.clone() };
    Finding {
        rule_id: rule_id.to_string(),
        tier: rule.tier.label().to_string(),
        blocking: rule.tier.is_blocking(),
        path: dir_path.to_string(),
        line: None,
        message,
    }
}

/// Run escape-hatch project check scripts, turning their `path:line: message` output into findings.
///
/// Fails closed: a script that cannot be spawned becomes a finding at the rule's tier, so a
/// block-tier check never silently passes because its command was missing.
pub fn script_check(config: &HarnessConfig) -> Vec<Finding> {
    let mut findings = Vec::new();
    for rule in &config.check.script {
        if rule.tier == Tier::Off {
            continue;
        }
        let rule_id = rule.id.as_deref().unwrap_or("project_script");
        match crate::check::run_diagnostics(&rule.run) {
            Ok(diagnostics) => {
                for (path, line_number, message) in diagnostics {
                    findings.push(script_finding(rule.tier, rule_id, path, Some(line_number), message));
                }
            }
            Err(error) => {
                eprintln!("swe-harness: {error}");
                findings.push(script_finding(
                    rule.tier,
                    rule_id,
                    rule.run.clone(),
                    None,
                    format!("project check script could not run: {error}"),
                ));
            }
        }
    }
    findings
}

/// Build a finding for a project script result at the rule's tier.
fn script_finding(tier: Tier, rule_id: &str, path: String, line: Option<usize>, message: String) -> Finding {
    Finding {
        rule_id: rule_id.to_string(),
        tier: tier.label().to_string(),
        blocking: tier.is_blocking(),
        path,
        line,
        message,
    }
}

/// The immediate child file names of a directory, or `None` (reported) when it cannot be read.
fn child_files(dir: &Path) -> Option<Vec<String>> {
    match std::fs::read_dir(dir) {
        Ok(entries) => Some(
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.file_type().map(|kind| kind.is_file()).unwrap_or(false))
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect(),
        ),
        Err(error) => {
            eprintln!("swe-harness: could not read directory {}: {error}", dir.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ScriptRule, StructureRule};
    use std::collections::BTreeMap;

    /// A unique, freshly created temp directory for a test.
    fn temp_dir(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("swe-repo-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// A structure rule fixture over `dir="**"`.
    fn structure(requires: &[&str]) -> StructureRule {
        StructureRule {
            id: None,
            dir: "**".to_string(),
            requires: requires.iter().map(|s| s.to_string()).collect(),
            headings: BTreeMap::new(),
            reason: String::new(),
            tier: Tier::Flag,
        }
    }

    /// A structure rule flags a missing required file and passes when present.
    #[test]
    fn structure_flags_missing_required_file() {
        let base = temp_dir("requires");
        let feature = base.join("feature");
        std::fs::create_dir_all(&feature).expect("mkdir");
        let mut config = HarnessConfig::default();
        config.check.structure = vec![structure(&["README.md"])];
        assert_eq!(structure_check(&[feature.clone()], &config).len(), 1);
        std::fs::write(feature.join("README.md"), "x").expect("write");
        assert!(structure_check(&[feature.clone()], &config).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A `requires` glob matches a child by pattern, not only a literal name.
    #[test]
    fn structure_requires_match_by_glob() {
        let base = temp_dir("glob");
        let feature = base.join("feature");
        std::fs::create_dir_all(&feature).expect("mkdir");
        std::fs::write(feature.join("thing.rs"), "x").expect("write");
        let mut config = HarnessConfig::default();
        config.check.structure = vec![structure(&["*.rs"])];
        assert!(structure_check(&[feature.clone()], &config).is_empty());
        config.check.structure[0].requires = vec!["*.py".to_string()];
        assert_eq!(structure_check(&[feature.clone()], &config).len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A required heading is flagged when absent and clean when present.
    #[test]
    fn structure_flags_missing_heading() {
        let base = temp_dir("headings");
        let feature = base.join("feature");
        std::fs::create_dir_all(&feature).expect("mkdir");
        std::fs::write(feature.join("README.md"), "# Feature\n\nintro text\n").expect("write");
        let mut rule = structure(&[]);
        rule.headings.insert("README.md".to_string(), vec!["## API".to_string()]);
        let mut config = HarnessConfig::default();
        config.check.structure = vec![rule];
        // README lacks "## API": flagged.
        assert_eq!(structure_check(&[feature.clone()], &config).len(), 1);
        // Add the heading: clean.
        std::fs::write(feature.join("README.md"), "# Feature\n\n## API\n").expect("write");
        assert!(structure_check(&[feature.clone()], &config).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A file required only for its headings is flagged as missing when it is absent.
    #[test]
    fn structure_flags_missing_heading_file() {
        let base = temp_dir("missingfile");
        let feature = base.join("feature");
        std::fs::create_dir_all(&feature).expect("mkdir");
        let mut rule = structure(&[]);
        rule.headings.insert("API.md".to_string(), vec!["## X".to_string()]);
        let mut config = HarnessConfig::default();
        config.check.structure = vec![rule];
        // The file is absent entirely: flagged once as missing, not once per heading.
        let found = structure_check(&[feature.clone()], &config);
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("missing or unreadable"));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A project script's output becomes a finding; a script that cannot run fails closed.
    #[test]
    fn script_output_and_fail_closed() {
        let mut config = HarnessConfig::default();
        config.check.script = vec![ScriptRule {
            id: Some("echo_check".to_string()),
            run: "echo src/x.gd:3: bad thing".to_string(),
            tier: Tier::Flag,
        }];
        let found = script_check(&config);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "src/x.gd");
        assert_eq!(found[0].line, Some(3));
        // A command that cannot spawn fails closed at the rule's tier.
        config.check.script = vec![ScriptRule {
            id: Some("missing".to_string()),
            run: "this-command-does-not-exist-xyz-12345".to_string(),
            tier: Tier::Block,
        }];
        let found = script_check(&config);
        assert_eq!(found.len(), 1);
        assert!(found[0].blocking && found[0].message.contains("could not run"));
    }
}
