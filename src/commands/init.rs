//! The init command: scaffold the harness into a target repository.
//!
//! Writes the config, canonical rule set, workspace conventions, reviewer, and generated
//! agent docs into a directory, without clobbering anything already there. The templates
//! are embedded in the binary, so init needs no files from the harness source tree.

use std::path::Path;

use anyhow::{Context, Result};

use crate::cli::InitArgs;
use crate::config::HarnessConfig;
use crate::rules::{compile, RuleSet};

/// The canonical rule set, embedded at build time.
const RULES: &str = include_str!("../../rules/rules.toml");
/// The default project config, embedded at build time.
const CONFIG: &str = include_str!("../../harness.config.toml");
/// The workspace guide, embedded at build time.
const WORKSPACE_README: &str = include_str!("../../ai_workspace/README.md");
/// The ADR template, embedded at build time.
const ADR_TEMPLATE: &str = include_str!("../../ai_workspace/adr/0000-template.md");
/// The brief template, embedded at build time.
const BRIEF_TEMPLATE: &str = include_str!("../../ai_workspace/briefs/_template.md");
/// The glossary guide, embedded at build time.
const GLOSSARY_README: &str = include_str!("../../docs/glossary/README.md");
/// The agent-agnostic reviewer instructions, embedded at build time.
const REVIEWER: &str = include_str!("../../reviewer/REVIEW.md");
/// The swe-verify verification swarm skill, embedded at build time.
const SWE_VERIFY_SKILL: &str = include_str!("../../adapters/claude-code/skills/swe-verify/SKILL.md");
/// The Claude Code reviewer subagent definition, embedded at build time.
const REVIEWER_AGENT: &str = include_str!("../../adapters/claude-code/agents/harness-reviewer.md");

/// The Claude Code hook settings for an installed `swe-harness` (on PATH).
///
/// This differs from the harness's own repo snippet, which points at a local build; a
/// scaffolded repo expects `swe-harness` to be installed globally (via `cargo install`).
const CLAUDE_SETTINGS: &str = r#"{
  "hooks": {
    "PostToolUse": [
      { "matcher": "Edit|Write|MultiEdit", "hooks": [{ "type": "command", "command": "swe-harness hook post-edit" }] }
    ],
    "Stop": [
      { "hooks": [{ "type": "command", "command": "swe-harness hook stop" }] }
    ],
    "SessionStart": [
      { "matcher": "startup|resume|clear", "hooks": [{ "type": "command", "command": "swe-harness hook session-start" }] }
    ]
  }
}
"#;

/// The transient, per-working-tree paths the scaffolded repo should gitignore.
const GITIGNORE_ENTRIES: &[&str] =
    &["ai_workspace/scratch/", "ai_workspace/history/", "ai_workspace/verification/"];

/// A fresh, empty concept registry for a new repo.
const REGISTRY_SEED: &str = "\
# concepts.toml
#
# The concept registry: a living index of this repo's core abstractions and where each
# lives. Consult it before introducing a new class, type, or paradigm.
#   exact match  -> reuse the existing concept
#   clear gap    -> a new concept is warranted
#   near-match   -> ambiguous; forward to the user, do not guess
# Fields: name, kind, location, purpose, implementers (optional), invariants (optional).

schema = 1
";

/// Scaffold the harness into the target directory.
pub fn run(args: &InitArgs) -> Result<bool> {
    let base = &args.dir;
    // Write every static template, skipping anything already present.
    let templates: &[(&str, &str)] = &[
        ("harness.config.toml", CONFIG),
        ("rules/rules.toml", RULES),
        ("ai_workspace/README.md", WORKSPACE_README),
        ("ai_workspace/adr/0000-template.md", ADR_TEMPLATE),
        ("ai_workspace/briefs/_template.md", BRIEF_TEMPLATE),
        ("ai_workspace/registry/concepts.toml", REGISTRY_SEED),
        ("docs/glossary/README.md", GLOSSARY_README),
        ("reviewer/REVIEW.md", REVIEWER),
        // The live Claude Code enforcement layer: the swarm skill and the reviewer.
        (".claude/skills/swe-verify/SKILL.md", SWE_VERIFY_SKILL),
        (".claude/agents/harness-reviewer.md", REVIEWER_AGENT),
    ];
    for (relative, content) in templates {
        write_if_absent(base, relative, content)?;
    }

    // Install the hooks, falling back to the local overlay if settings.json already exists.
    install_hook_settings(base)?;

    // Ensure the transient workspace directories exist.
    for dir in ["ai_workspace/scratch", "ai_workspace/history"] {
        std::fs::create_dir_all(base.join(dir)).with_context(|| format!("creating {dir}"))?;
    }

    // Gitignore the transient, per-working-tree state (keeping the durable workspace).
    ensure_gitignore(base, GITIGNORE_ENTRIES)?;

    // Generate the agent docs from the just-written rule set and default config.
    let ruleset: RuleSet = toml::from_str(RULES).context("parsing embedded rules")?;
    let config = HarnessConfig::default();
    for (name, content) in compile::documents(&ruleset, &config) {
        write_if_absent(base, name, &content)?;
    }

    // Point the user at the next steps.
    println!();
    println!("harness initialized in {}", base.display());
    println!("next:");
    println!("  - ensure 'swe-harness' is on PATH (install it with: cargo install --git <repo-url>)");
    println!("  - open the repo in Claude Code, trust the workspace, and run /hooks to confirm");
    println!("  - run 'swe-harness check .' for the gate, 'swe-harness score .' for metrics");
    Ok(true)
}

/// Install the Claude Code hook settings without clobbering an existing configuration.
///
/// On a fresh repo the hooks become `.claude/settings.json`. If that file already exists,
/// the hooks are written to `.claude/settings.local.json` instead, which Claude Code merges
/// with the existing settings, so init just works with no manual merge. If both already
/// exist, the user is told to merge by hand rather than guessing a merge of their config.
fn install_hook_settings(base: &Path) -> Result<()> {
    let primary = base.join(".claude/settings.json");
    let overlay = base.join(".claude/settings.local.json");
    if !primary.exists() {
        // Fresh repo: the hooks are the main settings file.
        write_if_absent(base, ".claude/settings.json", CLAUDE_SETTINGS)?;
    } else if !overlay.exists() {
        // settings.json is taken: write to the local overlay, which Claude Code merges.
        write_if_absent(base, ".claude/settings.local.json", CLAUDE_SETTINGS)?;
        println!("  note   .claude/settings.json existed; wrote hooks to settings.local.json");
    } else {
        // Both exist: do not guess a merge of the user's config.
        println!("  skip   .claude/settings.json and settings.local.json exist; merge the hooks by hand");
    }
    Ok(())
}

/// Ensure `.gitignore` under `base` contains each entry, appending any that are missing.
fn ensure_gitignore(base: &Path, entries: &[&str]) -> Result<()> {
    let path = base.join(".gitignore");
    // Read the existing file, distinguishing "absent" (start empty) from a real read error.
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    // Keep only the entries not already listed.
    let missing: Vec<&str> = entries
        .iter()
        .copied()
        .filter(|entry| !existing.lines().any(|line| line.trim() == *entry))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    // Append the missing entries under a labeled block, preserving existing content.
    let mut out = existing;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("\n# agent-swe-harness: transient, per-working-tree state\n");
    for entry in &missing {
        out.push_str(entry);
        out.push('\n');
    }
    std::fs::write(&path, out).with_context(|| format!("writing {}", path.display()))?;
    println!("  update .gitignore (+{} entries)", missing.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unique, freshly created temp directory for a test.
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("swe-harness-init-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// ensure_gitignore appends only missing entries, preserves existing ones, and is idempotent.
    #[test]
    fn gitignore_appends_missing_and_preserves_existing() {
        let dir = temp_dir("gitignore");
        // Seed an existing .gitignore with an unrelated line and one of the entries.
        std::fs::write(dir.join(".gitignore"), "target/\nai_workspace/scratch/\n").expect("seed");
        ensure_gitignore(&dir, GITIGNORE_ENTRIES).expect("first run");
        let after = std::fs::read_to_string(dir.join(".gitignore")).expect("read");
        // Pre-existing content is preserved.
        assert!(after.contains("target/"));
        // An already-present entry is not duplicated.
        assert_eq!(after.matches("ai_workspace/scratch/").count(), 1);
        // The missing entries were appended.
        assert!(after.contains("ai_workspace/history/"));
        assert!(after.contains("ai_workspace/verification/"));
        // A second run changes nothing (idempotent).
        ensure_gitignore(&dir, GITIGNORE_ENTRIES).expect("second run");
        assert_eq!(after, std::fs::read_to_string(dir.join(".gitignore")).expect("read again"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ensure_gitignore creates the file with every entry when none exists.
    #[test]
    fn gitignore_created_when_absent() {
        let dir = temp_dir("gitignore-absent");
        ensure_gitignore(&dir, GITIGNORE_ENTRIES).expect("run");
        let text = std::fs::read_to_string(dir.join(".gitignore")).expect("read");
        for entry in GITIGNORE_ENTRIES {
            assert!(text.contains(entry), "entry {entry} present");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On a fresh repo, the hooks are written to settings.json.
    #[test]
    fn hook_settings_written_fresh() {
        let dir = temp_dir("settings-fresh");
        install_hook_settings(&dir).expect("install");
        let settings = std::fs::read_to_string(dir.join(".claude/settings.json")).expect("settings written");
        assert!(settings.contains("swe-harness hook post-edit"));
        // A fresh repo needs no local overlay.
        assert!(!dir.join(".claude/settings.local.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When settings.json already exists, the hooks fall back to the local overlay.
    #[test]
    fn hook_settings_fall_back_to_local_overlay() {
        let dir = temp_dir("settings-fallback");
        // Pre-create a settings.json so the primary slot is taken.
        std::fs::create_dir_all(dir.join(".claude")).expect("mkdir .claude");
        std::fs::write(dir.join(".claude/settings.json"), "{}\n").expect("seed settings");
        install_hook_settings(&dir).expect("install");
        // The existing file is untouched.
        assert_eq!(std::fs::read_to_string(dir.join(".claude/settings.json")).expect("read"), "{}\n");
        // The hooks land in the merged local overlay.
        let overlay = std::fs::read_to_string(dir.join(".claude/settings.local.json")).expect("overlay written");
        assert!(overlay.contains("swe-harness hook stop"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When both settings files already exist, init clobbers neither and skips.
    #[test]
    fn hook_settings_skip_when_both_exist() {
        let dir = temp_dir("settings-both");
        // Pre-create both the primary settings and the local overlay.
        std::fs::create_dir_all(dir.join(".claude")).expect("mkdir .claude");
        std::fs::write(dir.join(".claude/settings.json"), "{\"a\":1}\n").expect("seed settings");
        std::fs::write(dir.join(".claude/settings.local.json"), "{\"b\":2}\n").expect("seed overlay");
        install_hook_settings(&dir).expect("install");
        // Neither file is modified: the user's config is left for a manual merge.
        assert_eq!(
            std::fs::read_to_string(dir.join(".claude/settings.json")).expect("read"),
            "{\"a\":1}\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(".claude/settings.local.json")).expect("read"),
            "{\"b\":2}\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Write `content` to `base/relative`, creating parents, unless the file already exists.
fn write_if_absent(base: &Path, relative: &str, content: &str) -> Result<()> {
    let path = base.join(relative);
    // Never clobber an existing file; report it as skipped.
    if path.exists() {
        println!("  skip   {relative} (exists)");
        return Ok(());
    }
    // Create the parent directory, then write the file.
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
    println!("  write  {relative}");
    Ok(())
}
