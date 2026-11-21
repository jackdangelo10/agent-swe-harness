//! The harness's Claude Code hooks, and merging them into `.claude/settings.json`.
//!
//! `init` writes a fresh settings file when none exists and otherwise merges the hooks into
//! the existing one, keeping the user's own hooks and settings and never duplicating on a
//! re-run. `uninstall` reverses the merge. Keeping this in one module gives install and
//! uninstall a single definition of what the harness adds and removes.

use anyhow::{bail, Result};
use serde_json::{json, Value};

/// The hooks the harness installs: (event, optional matcher, command).
const HARNESS_HOOKS: &[(&str, Option<&str>, &str)] = &[
    ("PostToolUse", Some("Edit|Write|MultiEdit"), "swe-harness hook post-edit"),
    ("PreToolUse", Some("Bash|PowerShell"), "swe-harness hook pre-tool-use"),
    ("Stop", None, "swe-harness hook stop"),
    ("SessionStart", Some("startup|resume|clear"), "swe-harness hook session-start"),
];

/// The substring that marks a command hook as the harness's own.
const HARNESS_COMMAND: &str = "swe-harness hook";

/// Pretty-printed settings JSON containing only the harness hooks, for a fresh install.
pub fn fresh_settings() -> String {
    let mut settings = json!({});
    merge_into(&mut settings);
    // serde_json always serializes a Value successfully.
    format!("{}\n", serde_json::to_string_pretty(&settings).unwrap_or_default())
}

/// Merge the harness hooks into existing settings JSON.
///
/// Returns the new text and how many hooks were added (zero when already present, so a
/// re-run is idempotent). Errors only when the input is not a JSON object.
pub fn merge(settings_json: &str) -> Result<(String, usize)> {
    let mut settings: Value = serde_json::from_str(settings_json)?;
    if !settings.is_object() {
        bail!("settings.json is not a JSON object");
    }
    let added = merge_into(&mut settings);
    Ok((format!("{}\n", serde_json::to_string_pretty(&settings)?), added))
}

/// Remove the harness hooks from existing settings JSON.
///
/// Returns the new text and how many were removed. Other hooks and settings are untouched;
/// now-empty event arrays and an empty `hooks` object are pruned.
pub fn remove(settings_json: &str) -> Result<(String, usize)> {
    let mut settings: Value = serde_json::from_str(settings_json)?;
    let removed = remove_from(&mut settings);
    Ok((format!("{}\n", serde_json::to_string_pretty(&settings)?), removed))
}

/// Add each harness hook to the settings object if absent; return how many were added.
fn merge_into(settings: &mut Value) -> usize {
    let obj = match settings.as_object_mut() {
        Some(obj) => obj,
        None => return 0,
    };
    let hooks = match obj.entry("hooks").or_insert_with(|| json!({})).as_object_mut() {
        Some(hooks) => hooks,
        None => return 0,
    };
    let mut added = 0;
    for (event, matcher, command) in HARNESS_HOOKS {
        let array = match hooks.entry(*event).or_insert_with(|| json!([])).as_array_mut() {
            Some(array) => array,
            None => continue,
        };
        // Idempotency: do not add a hook whose command is already present.
        if array.iter().any(|entry| has_command(entry, command)) {
            continue;
        }
        array.push(hook_entry(matcher, command));
        added += 1;
    }
    added
}

/// Remove harness hook entries from every event array; prune empty arrays and the hooks key.
fn remove_from(settings: &mut Value) -> usize {
    let obj = match settings.as_object_mut() {
        Some(obj) => obj,
        None => return 0,
    };
    let hooks = match obj.get_mut("hooks").and_then(Value::as_object_mut) {
        Some(hooks) => hooks,
        None => return 0,
    };
    // Drop harness entries from each event's array, counting the removals.
    let mut removed = 0;
    for array in hooks.values_mut() {
        if let Some(array) = array.as_array_mut() {
            let before = array.len();
            array.retain(|entry| !is_harness_entry(entry));
            removed += before - array.len();
        }
    }
    // Prune now-empty event arrays, then an empty hooks object.
    hooks.retain(|_, array| array.as_array().map(|a| !a.is_empty()).unwrap_or(true));
    if hooks.is_empty() {
        obj.remove("hooks");
    }
    removed
}

/// Build a hook entry object for an event, with an optional matcher.
fn hook_entry(matcher: &Option<&str>, command: &str) -> Value {
    let inner = json!({ "type": "command", "command": command });
    match matcher {
        Some(matcher) => json!({ "matcher": matcher, "hooks": [inner] }),
        None => json!({ "hooks": [inner] }),
    }
}

/// Whether an event entry contains a command hook with exactly `command`.
fn has_command(entry: &Value, command: &str) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .map(|hooks| hooks.iter().any(|h| h.get("command").and_then(Value::as_str) == Some(command)))
        .unwrap_or(false)
}

/// Whether an event entry is one the harness installed (any `swe-harness hook` command).
fn is_harness_entry(entry: &Value) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .map(|hooks| {
            hooks.iter().any(|h| {
                h.get("command").and_then(Value::as_str).map(|c| c.contains(HARNESS_COMMAND)).unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh settings document contains all three harness hooks and parses.
    #[test]
    fn fresh_settings_has_the_hooks() {
        let text = fresh_settings();
        let value: Value = serde_json::from_str(&text).expect("valid json");
        let hooks = value.get("hooks").and_then(Value::as_object).expect("hooks object");
        assert!(hooks.contains_key("PostToolUse"));
        assert!(hooks.contains_key("PreToolUse"));
        assert!(hooks.contains_key("Stop"));
        assert!(hooks.contains_key("SessionStart"));
    }

    /// Merging into empty settings adds three hooks, and a re-merge adds none (idempotent).
    #[test]
    fn merge_is_idempotent() {
        let (once, added) = merge("{}").expect("merge");
        assert_eq!(added, 4);
        let (_twice, again) = merge(&once).expect("re-merge");
        assert_eq!(again, 0, "re-running adds nothing");
    }

    /// Merging preserves the user's existing hooks and other settings.
    #[test]
    fn merge_preserves_user_config() {
        let user = r#"{"permissions":{"allow":["Bash"]},"hooks":{"PostToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"my-linter"}]}]}}"#;
        let (merged, added) = merge(user).expect("merge");
        assert_eq!(added, 4);
        let value: Value = serde_json::from_str(&merged).expect("json");
        // The user's permissions are intact.
        assert!(value.get("permissions").is_some());
        // Both the user's linter and the harness hook live under PostToolUse.
        let post = value["hooks"]["PostToolUse"].as_array().expect("array");
        assert!(post.iter().any(|e| has_command(e, "my-linter")));
        assert!(post.iter().any(|e| has_command(e, "swe-harness hook post-edit")));
    }

    /// Remove takes out only the harness hooks and leaves the user's.
    #[test]
    fn remove_leaves_user_hooks() {
        let user = r#"{"hooks":{"PostToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"my-linter"}]}]}}"#;
        let (merged, _) = merge(user).expect("merge");
        let (removed, count) = remove(&merged).expect("remove");
        assert_eq!(count, 4);
        let value: Value = serde_json::from_str(&removed).expect("json");
        // The user's linter survives; no harness command remains.
        assert!(!removed.contains("swe-harness hook"));
        assert!(value["hooks"]["PostToolUse"].as_array().expect("array").iter().any(|e| has_command(e, "my-linter")));
    }

    /// Merging into non-object JSON is an error, never a silent overwrite of the file.
    #[test]
    fn merge_rejects_non_object() {
        assert!(merge("[]").is_err());
        assert!(merge("42").is_err());
    }

    /// Removing from a settings file that had only harness hooks prunes the hooks key.
    #[test]
    fn remove_prunes_empty_hooks() {
        let (merged, _) = merge("{}").expect("merge");
        let (removed, count) = remove(&merged).expect("remove");
        assert_eq!(count, 4);
        let value: Value = serde_json::from_str(&removed).expect("json");
        assert!(value.get("hooks").is_none(), "empty hooks object is pruned");
    }
}
