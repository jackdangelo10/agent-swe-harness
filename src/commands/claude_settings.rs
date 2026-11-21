//! The harness's Claude Code hooks, and merging them into `.claude/settings.json`.
//!
//! `init` writes a fresh settings file when none exists and otherwise merges the hooks into
//! the existing one, keeping the user's own hooks and settings and never duplicating on a
//! re-run. The merge also self-heals: a harness hook already present but whose matcher has
//! drifted from the canonical set is reconciled in place, so an old install comes current on a
//! plain re-run. `uninstall` reverses the merge. Keeping this in one module gives install and
//! uninstall a single definition of what the harness adds and removes.

use anyhow::{bail, Result};
use serde_json::{json, Value};

/// The hooks the harness installs: (event, optional matcher, command).
const HARNESS_HOOKS: &[(&str, Option<&str>, &str)] = &[
    ("PostToolUse", Some("Edit|Write|MultiEdit"), "swe-harness hook post-edit"),
    ("PostToolUse", Some("Bash|PowerShell"), "swe-harness hook post-bash"),
    ("PreToolUse", Some("Bash|PowerShell"), "swe-harness hook pre-tool-use"),
    ("Stop", None, "swe-harness hook stop"),
    ("SessionStart", Some("startup|resume|clear"), "swe-harness hook session-start"),
];

/// The substring that marks a command hook as the harness's own.
const HARNESS_COMMAND: &str = "swe-harness hook";

/// How a merge changed the settings.
#[derive(Debug, Default, Clone, Copy)]
pub struct MergeStats {
    /// Harness hooks that were absent and have been added.
    pub added: usize,
    /// Harness hooks that were present but whose matcher drifted and has been reconciled.
    pub healed: usize,
}

impl MergeStats {
    /// Whether the merge left the settings unchanged (nothing added or reconciled).
    pub fn is_noop(self) -> bool {
        self.added == 0 && self.healed == 0
    }
}

/// Pretty-printed settings JSON containing only the harness hooks, for a fresh install.
pub fn fresh_settings() -> String {
    let mut settings = json!({});
    merge_into(&mut settings);
    // serde_json always serializes a Value successfully.
    format!("{}\n", serde_json::to_string_pretty(&settings).unwrap_or_default())
}

/// Merge the harness hooks into existing settings JSON.
///
/// Returns the new text and how the merge changed it: hooks added, and harness hooks whose
/// matcher had drifted from the canonical set and were reconciled. Both are zero when nothing
/// changed, so a re-run is idempotent. Errors only when the input is not a JSON object.
pub fn merge(settings_json: &str) -> Result<(String, MergeStats)> {
    let mut settings: Value = serde_json::from_str(settings_json)?;
    if !settings.is_object() {
        bail!("settings.json is not a JSON object");
    }
    let stats = merge_into(&mut settings);
    Ok((format!("{}\n", serde_json::to_string_pretty(&settings)?), stats))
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

/// Add each harness hook that is absent, and reconcile the matcher of one already present but
/// drifted; return the counts of each.
fn merge_into(settings: &mut Value) -> MergeStats {
    let mut stats = MergeStats::default();
    let obj = match settings.as_object_mut() {
        Some(obj) => obj,
        None => return stats,
    };
    let hooks = match obj.entry("hooks").or_insert_with(|| json!({})).as_object_mut() {
        Some(hooks) => hooks,
        None => return stats,
    };
    for (event, matcher, command) in HARNESS_HOOKS {
        let array = match hooks.entry(*event).or_insert_with(|| json!([])).as_array_mut() {
            Some(array) => array,
            None => continue,
        };
        // An existing harness entry for this command is reconciled, not duplicated.
        if let Some(entry) = array.iter_mut().find(|entry| has_command(entry, command)) {
            // Self-heal: a harness-owned entry whose matcher drifted (e.g. Bash -> Bash|PowerShell)
            // is brought to the canonical matcher. A mixed entry (shared with a user command) is
            // left alone so we never rewrite the matcher the user chose for their own hook.
            if is_harness_owned(entry) && !matcher_matches(entry, matcher) {
                set_matcher(entry, matcher);
                stats.healed += 1;
            }
            continue;
        }
        array.push(hook_entry(matcher, command));
        stats.added += 1;
    }
    stats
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

/// Whether every command hook in this entry is a harness command, so its matcher is ours to
/// reconcile. A non-empty entry that mixes in a user command is not owned.
fn is_harness_owned(entry: &Value) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .map(|hooks| {
            !hooks.is_empty()
                && hooks.iter().all(|h| {
                    h.get("command").and_then(Value::as_str).map(|c| c.contains(HARNESS_COMMAND)).unwrap_or(false)
                })
        })
        .unwrap_or(false)
}

/// Whether this entry's matcher already equals the canonical one (both absent, or equal strings).
fn matcher_matches(entry: &Value, matcher: &Option<&str>) -> bool {
    entry.get("matcher").and_then(Value::as_str) == *matcher
}

/// Set this entry's matcher to the canonical value in place, or remove it when there is none.
fn set_matcher(entry: &mut Value, matcher: &Option<&str>) {
    if let Some(obj) = entry.as_object_mut() {
        match matcher {
            Some(value) => {
                obj.insert("matcher".to_string(), json!(value));
            }
            None => {
                obj.remove("matcher");
            }
        }
    }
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

    /// Merging into empty settings adds four hooks, and a re-merge changes nothing (idempotent).
    #[test]
    fn merge_is_idempotent() {
        let (once, stats) = merge("{}").expect("merge");
        assert_eq!(stats.added, 5);
        assert_eq!(stats.healed, 0);
        let (_twice, again) = merge(&once).expect("re-merge");
        assert!(again.is_noop(), "re-running changes nothing");
    }

    /// A harness hook whose matcher drifted (old Bash-only PreToolUse) is reconciled, not duplicated.
    #[test]
    fn merge_heals_a_drifted_matcher() {
        let old = r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"swe-harness hook pre-tool-use"}]}]}}"#;
        let (merged, stats) = merge(old).expect("merge");
        // The stale matcher is healed; the other four hooks are added.
        assert_eq!(stats.healed, 1);
        assert_eq!(stats.added, 4);
        let value: Value = serde_json::from_str(&merged).expect("json");
        let pre = value["hooks"]["PreToolUse"].as_array().expect("array");
        assert_eq!(pre.len(), 1, "no duplicate PreToolUse entry");
        assert_eq!(pre[0]["matcher"], "Bash|PowerShell");
        // A second merge is now a no-op.
        assert!(merge(&merged).expect("re-merge").1.is_noop());
    }

    /// A mixed entry (harness command sharing an entry with a user command) is never matcher-rewritten.
    #[test]
    fn merge_leaves_mixed_entry_alone() {
        let mixed = r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"swe-harness hook pre-tool-use"},{"type":"command","command":"my-guard"}]}]}}"#;
        let (merged, stats) = merge(mixed).expect("merge");
        assert_eq!(stats.healed, 0, "a mixed entry is never healed");
        let value: Value = serde_json::from_str(&merged).expect("json");
        assert_eq!(value["hooks"]["PreToolUse"][0]["matcher"], "Bash", "user matcher preserved");
    }

    /// A canonical no-matcher hook (Stop) that drifted to carry a matcher is healed by removing it.
    #[test]
    fn merge_heals_a_spurious_matcher() {
        let drifted = r#"{"hooks":{"Stop":[{"matcher":"Bash","hooks":[{"type":"command","command":"swe-harness hook stop"}]}]}}"#;
        let (merged, stats) = merge(drifted).expect("merge");
        assert_eq!(stats.healed, 1, "the spurious matcher is removed");
        let value: Value = serde_json::from_str(&merged).expect("json");
        let stop = value["hooks"]["Stop"].as_array().expect("array");
        assert_eq!(stop.len(), 1, "no duplicate Stop entry");
        assert!(stop[0].get("matcher").is_none(), "Stop has no matcher after healing");
    }

    /// Merging preserves the user's existing hooks and other settings.
    #[test]
    fn merge_preserves_user_config() {
        let user = r#"{"permissions":{"allow":["Bash"]},"hooks":{"PostToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"my-linter"}]}]}}"#;
        let (merged, stats) = merge(user).expect("merge");
        assert_eq!(stats.added, 5);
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
        assert_eq!(count, 5);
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
        assert_eq!(count, 5);
        let value: Value = serde_json::from_str(&removed).expect("json");
        assert!(value.get("hooks").is_none(), "empty hooks object is pruned");
    }
}
