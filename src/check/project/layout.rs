//! Test-layout policy: a file whose name marks it a test (by its language's convention) must live
//! in one of that language's configured test locations. Languages whose convention is to colocate
//! tests with source - Rust `#[cfg(test)]`, Go `_test.go`, TS/JS `.test` - have no policy and are
//! never flagged; Python and GDScript are nudged toward a test directory. All of it is overridable.

use std::collections::HashSet;

use crate::check::Finding;
use crate::config::TestsConfig;
use crate::lang::Language;
use crate::rules::Tier;

use super::{matches_path, suppressed};

/// The rule id reported for a misplaced test file.
const RULE_ID: &str = "test_layout";

/// Flag a marked test file that does not live under one of its language's test locations.
///
/// `path` is the normalized path and `language` its detected language. A disabled policy, a
/// language with no policy, a non-test file, or a test already in an allowed location produces
/// nothing; a justified `harness:allow test_layout` pragma suppresses it.
pub fn test_layout_findings(out: &mut Vec<Finding>, path: &str, language: Option<Language>, tests: &TestsConfig, allows: &HashSet<&str>) {
    if tests.tier == Tier::Off || suppressed(tests.tier, RULE_ID, allows) {
        return;
    }
    // The policy is chosen by the file's language; a language without one is not policed.
    let name = match language {
        Some(language) => language.name(),
        None => return,
    };
    let policy = match tests.policy_for(name) {
        Some(policy) => policy,
        None => return,
    };
    // Only files whose name marks them as tests for this language are subject to the policy.
    if !policy.markers.iter().any(|glob| matches_path(glob, path)) {
        return;
    }
    // A marked test file is fine when it lives under one of the language's allowed locations.
    if policy.locations.iter().any(|glob| matches_path(glob, path)) {
        return;
    }
    let locations = policy.locations.join(", ");
    out.push(Finding {
        rule_id: RULE_ID.to_string(),
        tier: tests.tier.label().to_string(),
        blocking: tests.tier.is_blocking(),
        path: path.to_string(),
        line: None,
        message: format!("{name} test file is outside its configured test locations ({locations})"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::policy::LanguagePolicy;
    use std::collections::BTreeMap;

    /// A TestsConfig at flag tier with the given per-language overrides.
    fn config(overrides: BTreeMap<String, LanguagePolicy>) -> TestsConfig {
        TestsConfig { tier: Tier::Flag, languages: overrides }
    }

    /// Python's built-in convention nudges tests into a directory: colocated is flagged, tests/ ok.
    #[test]
    fn python_default_nudges_tests_into_a_dir() {
        let config = config(BTreeMap::new());
        let none = HashSet::new();
        let mut flagged = Vec::new();
        test_layout_findings(&mut flagged, "src/widget/test_widget.py", Some(Language::Python), &config, &none);
        assert_eq!(flagged.len(), 1);
        let mut clean = Vec::new();
        test_layout_findings(&mut clean, "tests/test_widget.py", Some(Language::Python), &config, &none);
        assert!(clean.is_empty());
    }

    /// Rust has no built-in policy, so a colocated test file is never flagged (colocated is idiomatic).
    #[test]
    fn rust_colocated_tests_are_never_flagged() {
        let mut out = Vec::new();
        test_layout_findings(&mut out, "src/widget/widget_test.rs", Some(Language::Rust), &config(BTreeMap::new()), &HashSet::new());
        assert!(out.is_empty());
    }

    /// A repo can opt a language into a policy via config, overriding the built-in default.
    #[test]
    fn a_configured_override_applies() {
        let mut overrides = BTreeMap::new();
        overrides.insert("rust".to_string(), LanguagePolicy { markers: vec!["*_test.rs".to_string()], locations: vec!["tests/**".to_string()] });
        let mut out = Vec::new();
        test_layout_findings(&mut out, "src/widget_test.rs", Some(Language::Rust), &config(overrides), &HashSet::new());
        assert_eq!(out.len(), 1);
    }

    /// GDScript's built-in convention also nudges tests into a directory.
    #[test]
    fn gdscript_default_nudges_tests_into_a_dir() {
        let config = config(BTreeMap::new());
        let none = HashSet::new();
        let mut flagged = Vec::new();
        test_layout_findings(&mut flagged, "actors/test_player.gd", Some(Language::GdScript), &config, &none);
        assert_eq!(flagged.len(), 1);
        let mut clean = Vec::new();
        test_layout_findings(&mut clean, "test/test_player.gd", Some(Language::GdScript), &config, &none);
        assert!(clean.is_empty());
    }

    /// An override with empty markers disables the policy for that language.
    #[test]
    fn empty_markers_disable_a_language() {
        let mut overrides = BTreeMap::new();
        overrides.insert("python".to_string(), LanguagePolicy { markers: Vec::new(), locations: Vec::new() });
        let mut out = Vec::new();
        test_layout_findings(&mut out, "src/test_x.py", Some(Language::Python), &config(overrides), &HashSet::new());
        assert!(out.is_empty());
    }

    /// A disabled policy produces nothing even for a misplaced test.
    #[test]
    fn disabled_policy_is_inert() {
        let mut config = config(BTreeMap::new());
        config.tier = Tier::Off;
        let mut out = Vec::new();
        test_layout_findings(&mut out, "src/test_x.py", Some(Language::Python), &config, &HashSet::new());
        assert!(out.is_empty());
    }

    /// A matching `harness:allow test_layout` pragma suppresses a flag-tier finding.
    #[test]
    fn allow_pragma_suppresses() {
        let mut allows = HashSet::new();
        allows.insert(RULE_ID);
        let mut out = Vec::new();
        test_layout_findings(&mut out, "src/widget/test_widget.py", Some(Language::Python), &config(BTreeMap::new()), &allows);
        assert!(out.is_empty());
    }
}
