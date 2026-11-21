//! Claude Code hook handlers: the live enforcement surface wrapped around the agent.
//!
//! Each handler reads the hook's JSON payload from stdin and speaks the Claude Code hook
//! protocol back on stdout (or stderr with a non-zero exit), so the harness intercepts the
//! agent in real time rather than waiting to be run. The handlers form the enforcement loop:
//! `post-edit` catches cheap mechanical violations the moment a file is written, `post-bash`
//! folds any source file a shell command changed into the change set, `pre-tool-use` guards
//! shell commands before they run, `stop` refuses to let the turn end until the change set is
//! verified, and `session-start` injects the live rules and gate state (and snapshots the
//! session's git baseline) every session.

use std::io::Read;
use std::path::Path;

use anyhow::Result;
use serde_json::{json, Value};

use crate::check;
use crate::cli::{HookArgs, HookEvent};
use crate::commands::guard::{self, Decision};
use crate::commands::verify::{self, Gate};
use crate::config::HarnessConfig;
use crate::lang::Language;
use crate::rules::RuleSet;
use crate::source::SourceFile;

/// Dispatch a hook event to its handler.
pub fn run(args: &HookArgs) -> Result<bool> {
    // Load config and the rule set once; a missing rule set yields defaults, a malformed
    // one surfaces an error rather than silently reverting.
    let config = HarnessConfig::load(&args.config)?;
    let ruleset = RuleSet::load(&args.rules)?;
    match args.event {
        HookEvent::PostEdit => post_edit(&config, &ruleset),
        HookEvent::PostBash => post_bash(&config),
        HookEvent::PreToolUse => pre_tool_use(&config),
        HookEvent::Stop => stop(&config),
        HookEvent::SessionStart => session_start(&config),
    }
}

/// PostToolUse on Bash: fold any source file a shell command changed into the ledger.
///
/// Shell edits bypass the edit-tool hook, so without this a file written by sed or a script
/// would never enter the change set. The change is read from git (dirty source files not dirty
/// at session start), not the payload, so the stdin is simply drained to keep the protocol clean.
fn post_bash(config: &HarnessConfig) -> Result<bool> {
    let _ = read_stdin();
    verify::record_shell_changes(&config.workspace.dir)?;
    Ok(true)
}

/// PreToolUse: gate a shell command before it runs.
///
/// First the built-in merge gate denies merging a lane that has no passing verified record (this
/// applies even with no project guard rules). Then, if the repo configures guard rules, the first
/// matching rule denies or asks via a `permissionDecision`, with its reason shown to the agent;
/// with no merge match and no guard rules, the command runs untouched.
fn pre_tool_use(config: &HarnessConfig) -> Result<bool> {
    let payload = read_stdin();
    let value: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
    // Only shell commands carry a command string to guard.
    let command = match value.get("tool_input").and_then(|t| t.get("command")).and_then(Value::as_str) {
        Some(command) => command,
        None => return Ok(true),
    };
    // Built-in merge gate: a lane must have a passing attested record before it merges into main.
    if let Some(reason) = merge_decision(command, config) {
        emit_permission("deny", &reason);
        return Ok(true);
    }
    // Project guard rules are optional; with none, nothing further to check.
    if config.guard.rule.is_empty() {
        return Ok(true);
    }
    match guard::evaluate(command, &config.guard) {
        Decision::Allow => {}
        Decision::Deny(reason) => emit_permission("deny", &reason),
        Decision::Ask(reason) => emit_permission("ask", &reason),
    }
    Ok(true)
}

/// The merge-gate denial for `command` under `config`, or `None` to allow it.
///
/// The lane resolves in the repo root (the worktree the hook runs in, the config's base dir)
/// unless the command gives its own `-C` directory. Split from the hook's stdin handling so the
/// gate wiring is testable.
fn merge_decision(command: &str, config: &HarnessConfig) -> Option<String> {
    verify::merge_gate(command, &config.workspace.dir, config.repo_root())
}

/// Print a PreToolUse `permissionDecision` with its reason.
fn emit_permission(decision: &str, reason: &str) {
    let output = json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": decision,
            "permissionDecisionReason": reason,
        }
    });
    println!("{output}");
}

/// PostToolUse: check the edited file and feed any blocking violation back to Claude.
///
/// Exits with code 2 (feeding stderr to Claude) on a blocking finding so the agent must
/// fix it before continuing; surfaces flag-tier findings as non-blocking context instead.
fn post_edit(config: &HarnessConfig, ruleset: &RuleSet) -> Result<bool> {
    // The payload carries the edited file's absolute path under tool_input.file_path.
    let payload = read_stdin();
    let value: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
    let path = match value.get("tool_input").and_then(|t| t.get("file_path")).and_then(Value::as_str) {
        Some(path) => path,
        None => return Ok(true),
    };
    // Read the just-written file; if it is gone or binary, there is nothing to check.
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(_) => return Ok(true),
    };
    let file = SourceFile {
        path: path.into(),
        content,
        language: Language::from_path(Path::new(path)),
    };
    // Record the edit so the verification gate scopes to what the agent actually changed,
    // not the whole uncommitted tree.
    verify::record_touched(&config.workspace.dir, path)?;
    // Run only the per-file checks over the edited file.
    let report = check::evaluate_single(&file, config, ruleset);
    let blocking: Vec<_> = report.findings.iter().filter(|finding| finding.blocking).collect();
    // A blocking finding fails the edit: print it to stderr and exit 2 so Claude sees it.
    if !blocking.is_empty() {
        eprintln!("swe-harness blocked this edit; fix {path} before continuing:");
        for finding in &blocking {
            let location = finding.line.map(|line| format!(":{line}")).unwrap_or_default();
            eprintln!("  [{}] {path}{location} {}", finding.rule_id, finding.message);
        }
        std::process::exit(2);
    }
    // Flag-tier findings are advisory at edit time: surface them as context, do not block.
    let flags: Vec<_> = report.findings.iter().filter(|finding| !finding.blocking).collect();
    if !flags.is_empty() {
        let mut note = format!("swe-harness notes {} advisory finding(s) in {path}:\n", flags.len());
        for finding in &flags {
            note.push_str(&format!("  [{}] {}\n", finding.rule_id, finding.message));
        }
        emit_context("PostToolUse", &note);
    }
    Ok(true)
}

/// Stop: block the turn from ending until the change set has a passing verdict record.
///
/// This is the core of the enforcement: an unverified or failed change set blocks the turn
/// and tells Claude to run the verification swarm. A blocked (ambiguity) or clean/passing
/// gate lets the turn end, as does the loop-guard when the stop hook is already active.
fn stop(config: &HarnessConfig) -> Result<bool> {
    let payload = read_stdin();
    let value: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
    // Loop guard: if a stop hook is already blocking, never block again.
    if value.get("stop_hook_active").and_then(Value::as_bool).unwrap_or(false) {
        return Ok(true);
    }
    match verify::gate(&config.workspace.dir) {
        // Nothing to verify, or verification passed: let the turn end.
        Gate::Clean | Gate::Pass => Ok(true),
        // An abstraction ambiguity is the user's call: let Claude stop and ask them.
        Gate::Blocked => Ok(true),
        // A failed verification is fixable by Claude: keep it working.
        Gate::Fail => {
            block_stop(
                "swe-harness: verification FAILED a principle for the current change. Fix the \
                 cited violation(s), then run the swe-verify skill again to re-seal the gate \
                 before finishing.",
            );
            Ok(true)
        }
        // No record for this change set: force the verification swarm to run.
        Gate::Missing => {
            block_stop(
                "swe-harness: this change set is unverified. Run the swe-verify skill now: it \
                 judges the change across the engineering principles and seals the gate. \
                 (`swe-harness verify run` is the attested option; a lane must pass \
                 `swe-harness verify lane` before it merges.) You may not finish until the gate \
                 passes.",
            );
            Ok(true)
        }
    }
}

/// SessionStart: inject the live rules reminder and current gate state into the session.
fn session_start(config: &HarnessConfig) -> Result<bool> {
    // Snapshot the files already dirty in git, so later shell edits can be told from pre-existing
    // dirt. A read-only failure here must not abort the session, so it is reported, not propagated.
    if let Err(error) = verify::record_session_baseline(&config.workspace.dir) {
        eprintln!("swe-harness: could not record the session baseline: {error}");
    }
    let mut context = String::new();
    // State the enforcement contract up front.
    context.push_str(
        "You are operating under the agent-swe-harness. The engineering principles in \
         CLAUDE.md are enforced, not optional.\n",
    );
    context.push_str(
        "Before finishing any task that changes code, run the swe-verify skill: it judges your \
         change across the engineering principles and seals the gate, which the Stop hook blocks \
         you from finishing until it passes. `swe-harness verify run` is the attested option, and \
         a subagent lane must pass `swe-harness verify lane <branch>` before it merges into main.\n",
    );
    // Report the current gate so the session knows whether work is already pending.
    context.push_str(&format!("Current verification gate: {}.\n", verify::gate(&config.workspace.dir).label()));
    // Surface any open brief ambiguities that block implementation.
    let open = config.workspace.briefs_dir().map(|dir| check::briefs::check(&dir)).unwrap_or_default();
    if !open.is_empty() {
        context.push_str(&format!(
            "There are {} open brief ambiguit(ies) awaiting the user's decision; do not \
             implement past them.\n",
            open.len()
        ));
    }
    emit_context("SessionStart", &context);
    Ok(true)
}

/// Read all of stdin into a string, tolerating an empty or closed stream.
fn read_stdin() -> String {
    let mut buffer = String::new();
    let _ = std::io::stdin().read_to_string(&mut buffer);
    buffer
}

/// Print a `decision: block` object that stops the turn and tells Claude why.
fn block_stop(reason: &str) {
    let output = json!({ "decision": "block", "reason": reason });
    println!("{output}");
}

/// Print a `hookSpecificOutput.additionalContext` object injecting non-blocking context.
fn emit_context(event: &str, context: &str) {
    let output = json!({
        "hookSpecificOutput": {
            "hookEventName": event,
            "additionalContext": context,
        }
    });
    println!("{output}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::verify::{git_in, init_test_repo};

    /// The merge decision denies an unverified local lane and leaves a non-merge alone, resolving
    /// the lane in the config's base dir.
    #[test]
    fn merge_decision_gates_lanes_in_base_dir() {
        let repo = std::env::temp_dir().join(format!("swe-harness-hook-{}", std::process::id()));
        init_test_repo(&repo);
        git_in(&repo, &["branch", "lane"]);
        let mut config = HarnessConfig::default();
        config.base_dir = repo.clone();
        config.workspace.dir = repo.join("ai_workspace").to_string_lossy().to_string();
        // An unverified local lane is denied; a non-merge command is not gated.
        assert!(merge_decision("git merge --ff-only lane", &config).is_some());
        assert!(merge_decision("ls -la", &config).is_none());
        let _ = std::fs::remove_dir_all(&repo);
    }
}
