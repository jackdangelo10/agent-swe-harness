//! The command guard: deny/ask decisions for shell commands (the PreToolUse layer).
//!
//! Before a shell command runs, each configured rule is tried in order: a rule whose regex
//! matches the command fires, unless an environment escape hatch suppresses it, and (for the
//! refining conditions) when a staged file or a missing commit-message line applies. The first
//! rule to fire decides deny or ask; if none fire the command is allowed. Matching is on the
//! command text, so it works the same whatever shell runs it.
//!
//! The guard **fails closed**: a rule it cannot evaluate is treated as unsafe, not ignored. An
//! invalid regex denies the command as a misconfiguration, and a staged-path check that cannot
//! run (git unavailable) holds the command rather than letting it through silently.

use std::collections::BTreeMap;

use regex::Regex;

use crate::config::{GuardAction, GuardConfig, GuardRule};
use crate::glob;

/// The guard's decision for a command.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// No rule fired; defer to the agent's normal permission flow.
    Allow,
    /// Block the command, with a reason.
    Deny(String),
    /// Ask the user to confirm the command, with a reason.
    Ask(String),
}

/// Evaluate a shell command against the guard rules, reading env and staged files as needed.
pub fn evaluate(command: &str, config: &GuardConfig) -> Decision {
    let staged = staged_files();
    decide(command, &config.rule, &|key| std::env::var(key).ok(), staged.as_deref())
}

/// Decide a command's fate from the rules, with env and staged files injected for testing.
///
/// `staged` is `None` when the staged file list could not be determined, which fails closed.
fn decide(
    command: &str,
    rules: &[GuardRule],
    env: &dyn Fn(&str) -> Option<String>,
    staged: Option<&[String]>,
) -> Decision {
    // Fail closed: a rule the guard cannot compile is a misconfiguration, so deny, never pass.
    if let Some(reason) = misconfigured(rules) {
        return Decision::Deny(reason);
    }
    for rule in rules {
        if rule_fires(command, rule, env, staged) {
            let reason = rule_reason(rule);
            return match rule.action {
                GuardAction::Deny => Decision::Deny(reason),
                GuardAction::Ask => Decision::Ask(reason),
            };
        }
    }
    Decision::Allow
}

/// The first invalid regex across the rules, as a deny reason (fail closed), or `None`.
fn misconfigured(rules: &[GuardRule]) -> Option<String> {
    for rule in rules {
        if let Err(error) = Regex::new(&rule.pattern) {
            return Some(format!(
                "command guard misconfigured: invalid match pattern {:?} ({error}); fix harness.config.toml",
                rule.pattern
            ));
        }
        if let Some(required) = &rule.commit_msg_requires {
            if let Err(error) = Regex::new(required) {
                return Some(format!(
                    "command guard misconfigured: invalid commit_msg_requires {:?} ({error}); fix harness.config.toml",
                    required
                ));
            }
        }
    }
    None
}

/// Whether a rule fires for this command, given the environment and staged files.
///
/// Patterns are already validated by `misconfigured`, so compilation here cannot fail.
fn rule_fires(
    command: &str,
    rule: &GuardRule,
    env: &dyn Fn(&str) -> Option<String>,
    staged: Option<&[String]>,
) -> bool {
    // The command must match the rule's pattern.
    if !regex_matches(&rule.pattern, command) {
        return false;
    }
    // An environment escape hatch: skip the rule when every listed variable matches.
    if !rule.unless_env.is_empty() && env_all_match(&rule.unless_env, env) {
        return false;
    }
    // A staged-path rule fires on a matching staged file, or when the list is unknown (git
    // unavailable), which fails closed; a known list with no match does not fire.
    if !rule.staged.is_empty() {
        match staged {
            None => {}
            Some(files) if files.iter().any(|path| rule.staged.iter().any(|glob| glob::matches(glob, path))) => {}
            Some(_) => return false,
        }
    }
    // A commit-message rule fires when the required line is absent from the -m message (a
    // missing message counts as absent, which also fails closed).
    if let Some(required) = &rule.commit_msg_requires {
        if commit_message(command).map(|message| regex_matches(required, &message)).unwrap_or(false) {
            return false;
        }
    }
    true
}

/// Whether every expected environment variable holds its given value.
fn env_all_match(expected: &BTreeMap<String, String>, env: &dyn Fn(&str) -> Option<String>) -> bool {
    expected.iter().all(|(key, value)| env(key).as_deref() == Some(value.as_str()))
}

/// Whether `text` matches `pattern`, treating an invalid pattern as no match.
fn regex_matches(pattern: &str, text: &str) -> bool {
    Regex::new(pattern).map(|regex| regex.is_match(text)).unwrap_or(false)
}

/// The reason shown when a rule fires, falling back to naming the pattern.
fn rule_reason(rule: &GuardRule) -> String {
    if rule.reason.is_empty() {
        format!("blocked by a command-guard rule matching /{}/", rule.pattern)
    } else {
        rule.reason.clone()
    }
}

/// Extract the `-m` commit message from a command, if one is present.
fn commit_message(command: &str) -> Option<String> {
    // Match -m followed by a double-quoted, single-quoted, or bare argument.
    let pattern = Regex::new(r#"-m\s+("([^"]*)"|'([^']*)'|(\S+))"#).ok()?;
    let captures = pattern.captures(command)?;
    captures
        .get(2)
        .or_else(|| captures.get(3))
        .or_else(|| captures.get(4))
        .map(|matched| matched.as_str().to_string())
}

/// The files staged for commit, or `None` when git is unavailable or failed (fails closed).
///
/// An empty `Some` means git ran and nothing is staged; `None` means the list is unknown, so
/// a staged-path rule cannot be cleared and fires. The failure is reported, never swallowed.
fn staged_files() -> Option<Vec<String>> {
    match std::process::Command::new("git").args(["diff", "--cached", "--name-only"]).output() {
        Ok(output) if output.status.success() => {
            Some(String::from_utf8_lossy(&output.stdout).lines().map(str::to_string).collect())
        }
        Ok(output) => {
            eprintln!("swe-harness: git could not list staged files (exit {}); guard fails closed", output.status);
            None
        }
        Err(error) => {
            eprintln!("swe-harness: git unavailable for the command guard ({error}); guard fails closed");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a guard rule from its parts for a test.
    fn rule(action: GuardAction, pattern: &str) -> GuardRule {
        GuardRule {
            action,
            pattern: pattern.to_string(),
            reason: String::new(),
            unless_env: BTreeMap::new(),
            staged: Vec::new(),
            commit_msg_requires: None,
        }
    }

    /// No environment variables are set in these tests.
    fn no_env(_key: &str) -> Option<String> {
        None
    }

    /// An empty, known staged list.
    fn none_staged() -> Option<&'static [String]> {
        Some(&[])
    }

    /// A matching deny rule denies; a non-matching command is allowed.
    #[test]
    fn deny_on_match() {
        let rules = vec![rule(GuardAction::Deny, "rm -rf /")];
        assert!(matches!(decide("rm -rf /", &rules, &no_env, none_staged()), Decision::Deny(_)));
        assert_eq!(decide("ls -la", &rules, &no_env, none_staged()), Decision::Allow);
    }

    /// An ask rule asks, and the first matching rule wins.
    #[test]
    fn ask_and_first_match_wins() {
        let rules = vec![rule(GuardAction::Ask, "git push"), rule(GuardAction::Deny, "push")];
        assert!(matches!(decide("git push origin main", &rules, &no_env, none_staged()), Decision::Ask(_)));
    }

    /// An env escape hatch suppresses a rule when the variable matches.
    #[test]
    fn unless_env_suppresses() {
        let mut deny = rule(GuardAction::Deny, "terraform apply");
        deny.unless_env.insert("ALLOW_APPLY".to_string(), "1".to_string());
        let rules = vec![deny];
        assert!(matches!(decide("terraform apply", &rules, &no_env, none_staged()), Decision::Deny(_)));
        let env = |key: &str| (key == "ALLOW_APPLY").then(|| "1".to_string());
        assert_eq!(decide("terraform apply", &rules, &env, none_staged()), Decision::Allow);
    }

    /// A staged rule fires on a matching file, allows on a clean known list, and fails closed
    /// (fires) when the staged list is unknown.
    #[test]
    fn staged_refines_and_fails_closed() {
        let mut deny = rule(GuardAction::Deny, "git commit");
        deny.staged = vec!["**/*.pem".to_string()];
        let rules = vec![deny];
        let clean = ["src/a.rs".to_string()];
        let secret = ["keys/id.pem".to_string()];
        // Known clean list: allowed.
        assert_eq!(decide("git commit -m x", &rules, &no_env, Some(&clean)), Decision::Allow);
        // A staged .pem: denied.
        assert!(matches!(decide("git commit -m x", &rules, &no_env, Some(&secret)), Decision::Deny(_)));
        // Unknown staged list (git unavailable): fails closed, denied.
        assert!(matches!(decide("git commit -m x", &rules, &no_env, None), Decision::Deny(_)));
    }

    /// A commit-message rule fires when the required line is missing or there is no message.
    #[test]
    fn commit_msg_requires_fires_when_absent() {
        let mut deny = rule(GuardAction::Deny, "git commit");
        deny.commit_msg_requires = Some("JIRA-".to_string());
        let rules = vec![deny];
        assert!(matches!(decide(r#"git commit -m "fix bug""#, &rules, &no_env, none_staged()), Decision::Deny(_)));
        assert_eq!(decide(r#"git commit -m "JIRA-12 fix""#, &rules, &no_env, none_staged()), Decision::Allow);
        // No -m message at all is treated as the required line being absent (fail closed).
        assert!(matches!(decide("git commit", &rules, &no_env, none_staged()), Decision::Deny(_)));
    }

    /// An invalid regex in any rule denies the command as a misconfiguration (fail closed).
    #[test]
    fn invalid_pattern_fails_closed() {
        let rules = vec![rule(GuardAction::Deny, "[")];
        match decide("ls", &rules, &no_env, none_staged()) {
            Decision::Deny(reason) => assert!(reason.contains("misconfigured")),
            other => panic!("expected a misconfiguration deny, got {other:?}"),
        }
    }

    /// commit_message extracts double-quoted, single-quoted, and bare -m arguments.
    #[test]
    fn commit_message_extracts_each_form() {
        assert_eq!(commit_message(r#"git commit -m "a b""#).as_deref(), Some("a b"));
        assert_eq!(commit_message("git commit -m 'c d'").as_deref(), Some("c d"));
        assert_eq!(commit_message("git commit -m bare").as_deref(), Some("bare"));
        assert_eq!(commit_message("git status"), None);
    }
}
