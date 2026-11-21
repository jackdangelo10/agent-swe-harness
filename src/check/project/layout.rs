//! Test-layout policy: a file whose name marks it a test must live in a configured test location
//! (the unit / integration / e2e directories), so tests do not scatter next to source by accident.

use std::collections::HashSet;

use crate::check::Finding;
use crate::config::TestsConfig;
use crate::rules::Tier;

use super::{matches_path, suppressed};

/// The rule id reported for a misplaced test file.
const RULE_ID: &str = "test_layout";

/// Flag a marked test file that does not live under any configured test location.
///
/// `path` is the normalized file path. A disabled policy, a non-test file, or a test already in an
/// allowed location produces nothing; a justified `harness:allow test_layout` pragma suppresses it.
pub fn test_layout_findings(out: &mut Vec<Finding>, path: &str, tests: &TestsConfig, allows: &HashSet<&str>) {
    if tests.tier == Tier::Off || suppressed(tests.tier, RULE_ID, allows) {
        return;
    }
    // Only files whose name marks them as tests are subject to the layout policy.
    if !tests.markers.iter().any(|glob| matches_path(glob, path)) {
        return;
    }
    // A marked test file is fine when it lives under any allowed location.
    if tests.locations.iter().any(|glob| matches_path(glob, path)) {
        return;
    }
    let locations = tests.locations.join(", ");
    out.push(Finding {
        rule_id: RULE_ID.to_string(),
        tier: tests.tier.label().to_string(),
        blocking: tests.tier.is_blocking(),
        path: path.to_string(),
        line: None,
        message: format!("test file is outside the configured test locations ({locations})"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test-layout policy fixture over Python and TypeScript markers.
    fn policy() -> TestsConfig {
        TestsConfig {
            tier: Tier::Flag,
            markers: vec!["test_*.py".to_string(), "*.test.ts".to_string()],
            locations: vec!["tests/**".to_string(), "**/__tests__/**".to_string()],
        }
    }

    /// A marked test file outside the allowed locations is flagged; inside one, it is clean.
    #[test]
    fn misplaced_test_is_flagged_and_located_test_is_clean() {
        let policy = policy();
        let no_allows = HashSet::new();
        // Colocated next to source: flagged.
        let mut out = Vec::new();
        test_layout_findings(&mut out, "src/widget/test_widget.py", &policy, &no_allows);
        assert_eq!(out.len(), 1);
        // Under tests/, and under a __tests__ dir: clean.
        let mut clean = Vec::new();
        test_layout_findings(&mut clean, "tests/test_widget.py", &policy, &no_allows);
        test_layout_findings(&mut clean, "src/__tests__/widget.test.ts", &policy, &no_allows);
        assert!(clean.is_empty());
    }

    /// A non-test file is never subject to the policy.
    #[test]
    fn non_test_file_is_ignored() {
        let mut out = Vec::new();
        test_layout_findings(&mut out, "src/widget/widget.py", &policy(), &HashSet::new());
        assert!(out.is_empty());
    }

    /// A disabled policy produces nothing even for a misplaced test.
    #[test]
    fn disabled_policy_is_inert() {
        let mut policy = policy();
        policy.tier = Tier::Off;
        let mut out = Vec::new();
        test_layout_findings(&mut out, "src/test_x.py", &policy, &HashSet::new());
        assert!(out.is_empty());
    }

    /// A matching `harness:allow test_layout` pragma suppresses a flag-tier finding.
    #[test]
    fn allow_pragma_suppresses() {
        let mut allows = HashSet::new();
        allows.insert(RULE_ID);
        let mut out = Vec::new();
        test_layout_findings(&mut out, "src/widget/test_widget.py", &policy(), &allows);
        assert!(out.is_empty());
    }
}
