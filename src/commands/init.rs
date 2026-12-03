//! The init command: scaffold the harness into a target repository.
//!
//! Writes the config, canonical rule set, workspace conventions, reviewer, and generated
//! agent docs into a directory, without clobbering anything already there. The templates
//! are embedded in the binary, so init needs no files from the harness source tree.

use std::path::Path;

use anyhow::{Context, Result};

use crate::cli::InitArgs;
use crate::commands::claude_settings;
use crate::config::HarnessConfig;
use crate::rules::{compile, RuleSet};

/// The canonical rule set, embedded at build time.
const RULES: &str = include_str!("../../rules/rules.toml");
/// The verification dimensions `verify run` and the skill read, embedded at build time.
const VERIFY_DIMENSIONS: &str = include_str!("../../rules/verify_dimensions.toml");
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

/// The transient, per-working-tree paths the scaffolded repo should gitignore.
pub(crate) const GITIGNORE_ENTRIES: &[&str] =
    &["ai_workspace/scratch/", "ai_workspace/history/", "ai_workspace/verification/", "ai_workspace/efficiency/"];

/// The static templates init writes: (repo-relative path, embedded content).
const TEMPLATES: &[(&str, &str)] = &[
    ("harness.config.toml", CONFIG),
    ("rules/rules.toml", RULES),
    ("rules/verify_dimensions.toml", VERIFY_DIMENSIONS),
    ("ai_workspace/README.md", WORKSPACE_README),
    ("ai_workspace/adr/0000-template.md", ADR_TEMPLATE),
    ("ai_workspace/briefs/_template.md", BRIEF_TEMPLATE),
    ("ai_workspace/registry/concepts.toml", REGISTRY_SEED),
    ("docs/glossary/README.md", GLOSSARY_README),
    ("reviewer/REVIEW.md", REVIEWER),
    // The live Claude Code enforcement layer: the swarm skill and the reviewer subagent.
    (".claude/skills/swe-verify/SKILL.md", SWE_VERIFY_SKILL),
    (".claude/agents/harness-reviewer.md", REVIEWER_AGENT),
];

/// The agent docs init generates from the rule set, beyond the static templates.
const GENERATED_DOCS: &[&str] = &["CLAUDE.md", "AGENTS.md"];

/// Every file init scaffolds, as repo-relative paths, for `uninstall` to remove.
///
/// Derived from `TEMPLATES` plus the generated docs, so the install and uninstall views of
/// "what the harness wrote" cannot drift apart.
pub(crate) fn managed_files() -> Vec<&'static str> {
    TEMPLATES.iter().map(|(path, _)| *path).chain(GENERATED_DOCS.iter().copied()).collect()
}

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
    for (relative, content) in TEMPLATES {
        // Upgrade only byte-identical templates from the preceding release.
        let legacy = match *relative {
            ".claude/skills/swe-verify/SKILL.md" => Some(17793919930880408620_u64),
            ".claude/agents/harness-reviewer.md" => Some(4391643751262775160_u64),
            "harness.config.toml" => Some(6798293367085532492_u64),
            _ => None,
        };
        if let Some(expected) = legacy {
            let path = base.join(relative);
            if path.is_file() {
                let old = std::fs::read(&path)?;
                let fingerprint = old.iter().fold(0xcbf29ce484222325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3));
                if fingerprint == expected {
                    std::fs::write(path, content)?;
                    continue;
                }
            }
        }
        write_if_absent(base, relative, content)?;
    }

    // Install the hooks, falling back to the local overlay if settings.json already exists.
    install_hook_settings(base)?;
    crate::commands::efficiency::install(base)?;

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
    println!("  - set [files] include and the rule tiers in harness.config.toml FIRST, then run");
    println!("    'swe-harness baseline update' to grandfather existing code (so generated files");
    println!("    are not frozen in before you have configured what to scan)");
    Ok(true)
}

/// Install the Claude Code hook settings without clobbering an existing configuration.
///
/// On a fresh repo the hooks become `.claude/settings.json`. If that file already exists, the
/// harness hooks are merged into it, keeping the user's own hooks and settings; a re-run adds
/// nothing. A settings file that is not valid JSON is left untouched with a note to merge by
/// hand, since the harness will not risk the user's configuration.
fn install_hook_settings(base: &Path) -> Result<()> {
    let path = base.join(".claude/settings.json");
    if !path.exists() {
        // Fresh repo: the hooks are the main settings file.
        write_if_absent(base, ".claude/settings.json", &claude_settings::fresh_settings())?;
        return Ok(());
    }
    // Merge the hooks into the existing settings, idempotently.
    let existing = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    match claude_settings::merge(&existing) {
        Ok((_, stats)) if stats.is_noop() => {
            println!("  skip   .claude/settings.json (harness hooks already present)")
        }
        Ok((merged, stats)) => {
            std::fs::write(&path, merged).with_context(|| format!("writing {}", path.display()))?;
            println!(
                "  merge  .claude/settings.json (+{} hook(s), {} matcher(s) reconciled, existing settings kept)",
                stats.added, stats.healed
            );
        }
        Err(error) => {
            println!("  skip   .claude/settings.json ({error}); merge the hooks by hand");
        }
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
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When settings.json exists, the hooks merge in and the user's settings are kept.
    #[test]
    fn hook_settings_merge_into_existing() {
        let dir = temp_dir("settings-merge");
        std::fs::create_dir_all(dir.join(".claude")).expect("mkdir .claude");
        // An existing settings.json with the user's own config.
        std::fs::write(dir.join(".claude/settings.json"), "{\"permissions\":{\"allow\":[\"Bash\"]}}\n").expect("seed");
        install_hook_settings(&dir).expect("install");
        let settings = std::fs::read_to_string(dir.join(".claude/settings.json")).expect("read");
        // The hooks are merged in and the user's permissions are kept.
        assert!(settings.contains("swe-harness hook stop"));
        assert!(settings.contains("permissions"));
        // No overlay file is created.
        assert!(!dir.join(".claude/settings.local.json").exists());
        // A second install is idempotent: still exactly one post-edit hook.
        install_hook_settings(&dir).expect("re-install");
        let again = std::fs::read_to_string(dir.join(".claude/settings.json")).expect("read again");
        assert_eq!(again.matches("swe-harness hook post-edit").count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// init writes every file managed_files lists, so uninstall can remove them all.
    #[test]
    fn init_writes_the_managed_files() {
        let dir = temp_dir("managed");
        run(&crate::cli::InitArgs { dir: dir.clone() }).expect("init");
        for relative in managed_files() {
            assert!(dir.join(relative).exists(), "init must write {relative}");
        }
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
