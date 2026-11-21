//! Check: project-defined checks (banned patterns and path-scoped rules from config).
//!
//! These let a repo express its own rules in `harness.config.toml` without changing harness
//! code: `[[check.ban]]` flags a regex in the files it applies to (scoped by file globs, with
//! exemptions), and `[[check.path_rule]]` enforces that a pattern lives only inside, or never
//! inside, given folders. Each rule carries its own tier, so the findings are already tiered.

use std::collections::HashSet;

use regex::Regex;

use crate::check::{pragma, Finding};
use crate::config::{BanRule, HarnessConfig, PathRule};
use crate::rules::Tier;
use crate::source::SourceFile;

mod layout;
mod repo;
mod scope;

pub use repo::{script_check, structure_check};

/// Run the project-defined checks over one file (used by the per-file and edit-time paths).
///
/// Code files only, so a file's own patterns in config or docs never match themselves. A
/// flag-tier finding is suppressed by a `harness:allow <rule id>` pragma in the file, and a
/// rule whose tier is `off` produces nothing.
pub fn check_file(file: &SourceFile, config: &HarnessConfig) -> Vec<Finding> {
    if file.language.is_none() {
        return Vec::new();
    }
    let path = normalize(&file.path.display().to_string());
    let allows = pragma::allowed_rules(&file.content);
    let mut findings = Vec::new();
    for rule in &config.check.ban {
        ban_findings(&mut findings, file, &path, rule, &allows);
    }
    for rule in &config.check.path_rule {
        path_rule_findings(&mut findings, file, &path, rule, &allows);
    }
    // Test-layout policy: a marked test file must live in a configured test location.
    layout::test_layout_findings(&mut findings, &path, &config.tests, &allows);
    findings
}

/// Flag each line matching a banned pattern, when the file is in the rule's scope.
fn ban_findings(out: &mut Vec<Finding>, file: &SourceFile, path: &str, rule: &BanRule, allows: &HashSet<&str>) {
    let rule_id = rule.id.as_deref().unwrap_or("banned_pattern");
    // A disabled rule, an out-of-scope file, or a justified flag produces nothing.
    if rule.tier == Tier::Off || !in_scope(path, &rule.within, &rule.not_in) || suppressed(rule.tier, rule_id, allows) {
        return;
    }
    let pattern = match compile(&rule.pattern) {
        Some(pattern) => pattern,
        None => return,
    };
    // Flag every line whose in-scope region matches (whole line, comment, code, or string).
    for (index, line) in file.content.lines().enumerate() {
        let regions = scope::scoped_regions(line, rule.scope, file.language);
        if regions.iter().any(|region| pattern.is_match(region)) {
            out.push(finding(rule.tier, rule_id, file, index + 1, &rule.reason, &rule.pattern));
        }
    }
}

/// Flag lines matching a path-scoped pattern that appear where the rule forbids.
fn path_rule_findings(out: &mut Vec<Finding>, file: &SourceFile, path: &str, rule: &PathRule, allows: &HashSet<&str>) {
    let rule_id = rule.id.as_deref().unwrap_or("path_rule");
    if rule.tier == Tier::Off || suppressed(rule.tier, rule_id, allows) {
        return;
    }
    // A match violates the rule when the pattern is outside its allowed folders, or inside a
    // forbidden folder.
    let outside_only_in = !rule.only_in.is_empty() && !rule.only_in.iter().any(|glob| matches_path(glob, path));
    let inside_forbidden = rule.forbidden_in.iter().any(|glob| matches_path(glob, path));
    if !outside_only_in && !inside_forbidden {
        return;
    }
    let pattern = match compile(&rule.pattern) {
        Some(pattern) => pattern,
        None => return,
    };
    for (index, line) in file.content.lines().enumerate() {
        if pattern.is_match(line) {
            out.push(finding(rule.tier, rule_id, file, index + 1, &rule.reason, &rule.pattern));
        }
    }
}

/// Whether a flag-tier finding is justified away by a matching `harness:allow` pragma.
pub(super) fn suppressed(tier: Tier, rule_id: &str, allows: &HashSet<&str>) -> bool {
    tier == Tier::Flag && allows.contains(rule_id)
}

/// Whether a file is in a ban rule's scope: inside `within` (or all) and not in `not_in`.
fn in_scope(path: &str, within: &[String], not_in: &[String]) -> bool {
    let included = within.is_empty() || within.iter().any(|glob| matches_path(glob, path));
    let excluded = not_in.iter().any(|glob| matches_path(glob, path));
    included && !excluded
}

/// Match a glob against the path, and for a slash-less glob also the basename.
///
/// So `*.gd` matches any `.gd` file at any depth, while `src/**` matches by directory.
pub(super) fn matches_path(glob: &str, path: &str) -> bool {
    if crate::glob::matches(glob, path) {
        return true;
    }
    if !glob.contains('/') {
        if let Some(base) = path.rsplit('/').next() {
            return crate::glob::matches(glob, base);
        }
    }
    false
}

/// Compile a rule's pattern, reporting an invalid one to stderr and skipping the rule.
fn compile(pattern: &str) -> Option<Regex> {
    match Regex::new(pattern) {
        Ok(regex) => Some(regex),
        Err(error) => {
            eprintln!("swe-harness: invalid project-check pattern {pattern:?}: {error}");
            None
        }
    }
}

/// Build a tiered finding for a project-check match.
fn finding(tier: Tier, rule_id: &str, file: &SourceFile, line: usize, reason: &str, pattern: &str) -> Finding {
    // Use the rule's reason, falling back to naming the pattern.
    let message = if reason.is_empty() {
        format!("matches the project pattern /{pattern}/")
    } else {
        reason.to_string()
    };
    Finding {
        rule_id: rule_id.to_string(),
        tier: tier.label().to_string(),
        blocking: tier.is_blocking(),
        path: file.path.display().to_string(),
        line: Some(line),
        message,
    }
}

/// Normalize a path for glob matching: strip a leading `./`, forward slashes.
pub(super) fn normalize(path: &str) -> String {
    path.strip_prefix("./").unwrap_or(path).replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BanRule, PathRule, WhereScope};
    use crate::lang::Language;
    use std::path::PathBuf;

    /// Build a source file fixture.
    fn file(path: &str, content: &str) -> SourceFile {
        SourceFile { path: PathBuf::from(path), content: content.to_string(), language: Language::from_path(std::path::Path::new(path)) }
    }

    /// Run the project checks over every file, as the per-file loop does.
    fn check(files: &[SourceFile], config: &HarnessConfig) -> Vec<Finding> {
        files.iter().flat_map(|file| check_file(file, config)).collect()
    }

    /// A ban rule fixture.
    fn ban(pattern: &str, within: &[&str], not_in: &[&str]) -> BanRule {
        BanRule {
            id: None,
            pattern: pattern.to_string(),
            reason: String::new(),
            within: within.iter().map(|s| s.to_string()).collect(),
            not_in: not_in.iter().map(|s| s.to_string()).collect(),
            scope: WhereScope::Line,
            tier: Tier::Flag,
        }
    }

    /// A banned pattern flags matching lines in scope and skips exempt files.
    #[test]
    fn ban_flags_in_scope_and_skips_exempt() {
        let mut config = HarnessConfig::default();
        config.check.ban = vec![ban("TODO", &["*.gd"], &["legacy/**"])];
        let files = vec![
            file("src/a.gd", "func a():\n\t# TODO fix\n\tpass\n"),   // flagged
            file("legacy/b.gd", "# TODO old\n"),                     // exempt by not_in
            file("src/c.rs", "// TODO rust\n"),                       // not in scope (*.gd)
        ];
        let found = check(&files, &config);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "src/a.gd");
        assert_eq!(found[0].line, Some(2));
    }

    /// A path rule flags a pattern that appears outside its allowed folder.
    #[test]
    fn path_rule_only_in_flags_outside() {
        let mut config = HarnessConfig::default();
        config.check.path_rule = vec![PathRule {
            id: None,
            pattern: "class_name GameState".to_string(),
            reason: "the game state may live only in autoload/".to_string(),
            only_in: vec!["autoload/**".to_string()],
            forbidden_in: Vec::new(),
            tier: Tier::Block,
        }];
        let files = vec![
            file("autoload/game_state.gd", "class_name GameState\n"), // allowed
            file("src/other.gd", "class_name GameState\n"),            // flagged
        ];
        let found = check(&files, &config);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "src/other.gd");
        assert!(found[0].blocking, "block-tier path rule");
    }

    /// A path rule flags a pattern that appears inside a forbidden folder.
    #[test]
    fn path_rule_forbidden_in_flags_inside() {
        let mut config = HarnessConfig::default();
        config.check.path_rule = vec![PathRule {
            id: None,
            pattern: "print\\(".to_string(),
            reason: "no debug prints in release code".to_string(),
            only_in: Vec::new(),
            forbidden_in: vec!["src/release/**".to_string()],
            tier: Tier::Flag,
        }];
        let files = vec![
            file("src/release/a.gd", "print(\"x\")\n"), // flagged
            file("src/debug/b.gd", "print(\"y\")\n"),   // allowed
        ];
        let found = check(&files, &config);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "src/release/a.gd");
    }

    /// A rule whose tier is off produces no findings.
    #[test]
    fn off_tier_rule_is_skipped() {
        let mut config = HarnessConfig::default();
        let mut rule = ban("TODO", &[], &[]);
        rule.tier = Tier::Off;
        config.check.ban = vec![rule];
        assert!(check(&[file("src/a.gd", "## m\n# TODO\n")], &config).is_empty());
    }

    /// A flag-tier ban with an id is suppressed by a matching harness:allow pragma.
    #[test]
    fn pragma_allow_suppresses_a_named_rule() {
        let mut config = HarnessConfig::default();
        let mut rule = ban("print\\(", &[], &[]);
        rule.id = Some("no_print".to_string());
        config.check.ban = vec![rule];
        // Without the pragma, the print is flagged.
        assert_eq!(check(&[file("src/a.gd", "## m\nprint(\"x\")\n")], &config).len(), 1);
        // With a matching allow, it is suppressed.
        let allowed = file("src/a.gd", "## m\n# harness:allow no_print reason=debug build\nprint(\"x\")\n");
        assert!(check(&[allowed], &config).is_empty());
    }

    /// A ban scoped to code flags a match in code but not one only in a comment.
    #[test]
    fn ban_scoped_to_code_ignores_comments() {
        let mut config = HarnessConfig::default();
        let mut rule = ban("TODO", &[], &[]);
        rule.scope = WhereScope::Code;
        config.check.ban = vec![rule];
        // A TODO only in a comment is not flagged under `code` scope.
        assert!(check(&[file("src/a.gd", "## m\nvar x = 1  # TODO later\n")], &config).is_empty());
        // A TODO in the code portion is flagged.
        assert_eq!(check(&[file("src/b.gd", "## m\nvar TODO = 1\n")], &config).len(), 1);
    }

    /// Project checks skip non-code files, so config/docs never self-match.
    #[test]
    fn non_code_files_are_skipped() {
        let mut config = HarnessConfig::default();
        config.check.ban = vec![ban("TODO", &[], &[])];
        // A .toml file has no known language and is not scanned.
        assert!(check(&[file("notes.toml", "x = \"TODO\"\n")], &config).is_empty());
    }

}
