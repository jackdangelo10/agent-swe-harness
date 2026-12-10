//! The harness's Claude Code hooks, and merging them into `.claude/settings.json`.
//!
//! `init` writes a fresh settings file when none exists and otherwise merges the hooks into
//! the existing one, upgrading bare commands for minimal shell environments and keeping the user's own hooks and settings and never duplicating on a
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

/// Preserve normal executable lookup and include the Cargo install directory for hook shells.
const HOOK_PATH: &str = r#"PATH="${PATH:+$PATH:}${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin""#;

/// How a merge changed the settings.
#[derive(Debug, Default, Clone, Copy)]
pub struct MergeStats {
    /// Harness hooks that were absent and have been added.
    pub added: usize,
    /// Existing hook entries whose command or matcher was updated.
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
/// Returns the new text and counts of hooks added and entries upgraded for command or matcher drift. Both are zero when nothing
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

/// Add missing hooks and reconcile legacy commands and matchers in existing entries.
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
            let mut changed = false;
            if let Some(children) = entry["hooks"].as_array_mut() {
                for child in children {
                    if child["type"] == "command" && child["command"].as_str() == Some(command) {
                        child["command"] = json!(format!("{HOOK_PATH} {command}"));
                        changed = true;
                    }
                }
            }
            if is_harness_owned(entry) && !matcher_matches(entry, matcher) {
                set_matcher(entry, matcher);
                changed = true;
            }
            stats.healed += usize::from(changed);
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
    let inner = json!({ "type": "command", "command": format!("{HOOK_PATH} {command}") });
    match matcher {
        Some(matcher) => json!({ "matcher": matcher, "hooks": [inner] }),
        None => json!({ "hooks": [inner] }),
    }
}

/// Whether an event entry invokes the given command, including supported executable paths.
fn has_command(entry: &Value, command: &str) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .map(|hooks| hooks.iter().any(|h| matches_command(h, command)))
        .unwrap_or(false)
}

/// Recognize direct invocations, including explicit executable paths kept from earlier installs.
fn matches_command(hook: &Value, command: &str) -> bool {
    let Some(actual) = hook["command"].as_str() else { return false };
    if hook["type"] != "command" {
        return false;
    }
    if actual == command {
        return true;
    }
    if let Some(rest) = actual.strip_prefix(HOOK_PATH) {
        return rest.strip_prefix(' ') == Some(command);
    }
    // An explicit path may be shell-quoted and must invoke the same subcommand.
    let Some(args) = command.strip_prefix("swe-harness ") else { return false };
    let Some(path) = actual.strip_suffix(args).and_then(|s| s.strip_suffix(' ')) else { return false };
    let unquoted = path.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
        .or_else(|| path.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')));
    let path = match unquoted {
        Some(path) => path,
        None if !path.contains(char::is_whitespace) => path,
        None => return false,
    };
    path.ends_with("/swe-harness") && !path.contains([';', '|', '&', '<', '>', '`', '(', ')', '"', '\'', '\n'])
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
                    HARNESS_HOOKS.iter().any(|(_, _, command)| matches_command(h, command))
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
                HARNESS_HOOKS.iter().any(|(_, _, command)| matches_command(h, command))
            })
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh settings document contains the expected hook events and parses.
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

    /// Keep an explicitly configured binary when an existing consumer runs init again.
    #[test]
    fn merge_preserves_explicit_path() {
        let command = r#""/custom install/bin/swe-harness" hook stop"#;
        let old = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": command}]}]}});
        let (merged, stats) = merge(&old.to_string()).expect("merge");
        let settings: Value = serde_json::from_str(&merged).expect("settings");
        assert_eq!(stats.added, 4);
        assert_eq!(settings["hooks"]["Stop"], old["hooks"]["Stop"]);
    }

    /// Every accepted spelling of a harness command is recognized, and look-alikes are not.
    #[test]
    fn matches_command_accepts_paths_and_rejects_lookalikes() {
        let stop = "swe-harness hook stop";
        let hook = |command: &str| json!({"type": "command", "command": command});
        // The bare command, the PATH-prefixed form, and quoted or plain explicit paths match.
        assert!(matches_command(&hook(stop), stop));
        assert!(matches_command(&hook(&format!("{HOOK_PATH} {stop}")), stop));
        assert!(matches_command(&hook("'/opt/my tools/swe-harness' hook stop"), stop));
        assert!(matches_command(&hook("/usr/local/bin/swe-harness hook stop"), stop));
        assert!(matches_command(&hook("${CLAUDE_PROJECT_DIR}/target/release/swe-harness hook stop"), stop));
        // A different program, a different subcommand, or an unquoted path with spaces does not.
        assert!(!matches_command(&hook("/usr/local/bin/other-tool hook stop"), stop));
        assert!(!matches_command(&hook("/usr/local/bin/swe-harness hook post-edit"), stop));
        assert!(!matches_command(&hook("/my tools/swe-harness hook stop"), stop));
        // Shell metacharacters in the path could run something else first.
        assert!(!matches_command(&hook("evil;/bin/swe-harness hook stop"), stop));
        assert!(!matches_command(&hook("$(evil)/swe-harness hook stop"), stop));
        // Only command hooks count.
        assert!(!matches_command(&json!({"type": "prompt", "command": stop}), stop));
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

    /// A mixed entry (harness command sharing an entry with a user command) keeps its matcher; only
    /// the bare harness command in it is upgraded.
    #[test]
    fn merge_upgrades_command_but_keeps_matcher_in_mixed_entry() {
        let mixed = r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"swe-harness hook pre-tool-use"},{"type":"command","command":"my-guard"}]}]}}"#;
        let (merged, stats) = merge(mixed).expect("merge");
        assert_eq!(stats.healed, 1, "the bare command is upgraded");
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
