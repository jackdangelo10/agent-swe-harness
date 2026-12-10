//! The init command: scaffold the harness into a target repository.
//!
//! Writes the config, canonical rule set, workspace conventions, reviewer, and generated
//! agent docs into a directory. A re-run upgrades a repo installed by an earlier version: a
//! template still identical to a version the harness shipped is replaced, one the project edited
//! is kept, and generated docs are recompiled from the repo's own rules and config. The
//! templates are embedded in the binary, so init needs no files from the harness source tree.

mod pristine;

use std::path::Path;

use anyhow::{Context, Result};

use crate::cli::InitArgs;
use crate::commands::claude_settings;
use crate::config::HarnessConfig;
use crate::rules::{compile, RuleSet};

/// Where the canonical rule set lives in a scaffolded repo.
const RULES_PATH: &str = "rules/rules.toml";
/// Where the project config lives in a scaffolded repo.
const CONFIG_PATH: &str = "harness.config.toml";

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
    (CONFIG_PATH, CONFIG),
    (RULES_PATH, RULES),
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
    // Write each template, upgrading an untouched older copy and keeping a customized one.
    for (relative, content) in TEMPLATES {
        install_template(base, relative, content)?;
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

    // Regenerate the agent docs from the repo's own rules and config.
    generate_docs(base)?;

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

/// What `init` does with one template, given what is already on disk.
#[derive(Debug, PartialEq, Eq)]
enum TemplateAction {
    /// Nothing is there (or it is project data): write only if absent.
    WriteIfAbsent,
    /// The file already matches the current template.
    Current,
    /// The file is an untouched copy of an older shipped version: replace it.
    Upgrade,
    /// The project edited the file: leave it alone.
    Keep,
}

/// Decide the action for a template from the existing bytes and whether they are a shipped version.
fn template_action(tracked: bool, existing: Option<&[u8]>, content: &str, shipped: impl Fn(&[u8]) -> bool) -> TemplateAction {
    match existing {
        Some(bytes) if tracked => {
            if pristine::fingerprint(bytes) == pristine::fingerprint(content.as_bytes()) {
                TemplateAction::Current
            } else if shipped(bytes) {
                TemplateAction::Upgrade
            } else {
                TemplateAction::Keep
            }
        }
        _ => TemplateAction::WriteIfAbsent,
    }
}

/// Install one template: write it when absent, replace an untouched copy of an older shipped
/// version, and keep anything the project has edited.
fn install_template(base: &Path, relative: &str, content: &str) -> Result<()> {
    let path = base.join(relative);
    let existing = match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let shipped = |bytes: &[u8]| pristine::is_shipped_version(relative, bytes);
    match template_action(pristine::is_tracked(relative), existing.as_deref(), content, shipped) {
        TemplateAction::WriteIfAbsent => write_if_absent(base, relative, content)?,
        TemplateAction::Current => println!("  skip   {relative} (current)"),
        TemplateAction::Upgrade => {
            std::fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
            println!("  upgrade {relative}");
        }
        TemplateAction::Keep if relative == RULES_PATH => {
            println!("  keep   {relative} (customized){}", missing_rules_note(existing.as_deref().unwrap_or_default()))
        }
        TemplateAction::Keep => println!("  keep   {relative} (customized; the newer default was not applied)"),
    }
    Ok(())
}

/// Name the default rules a customized rule set lacks, so the project can adopt them by hand.
fn missing_rules_note(existing: &[u8]) -> String {
    let current: Option<RuleSet> = toml::from_str(RULES).ok();
    let theirs: Option<RuleSet> = std::str::from_utf8(existing).ok().and_then(|text| toml::from_str(text).ok());
    let (Some(current), Some(theirs)) = (current, theirs) else {
        return "; it could not be compared with the current defaults".to_string();
    };
    let missing: Vec<&str> = current
        .rules
        .iter()
        .filter(|rule| !theirs.rules.iter().any(|own| own.id == rule.id))
        .map(|rule| rule.id.as_str())
        .collect();
    if missing.is_empty() {
        String::new()
    } else {
        format!("; default rules it lacks: {}", missing.join(", "))
    }
}

/// Generate CLAUDE.md and AGENTS.md from the repo's rule set and config.
///
/// A doc that is absent or carries the generated marker is written; a hand-written one is kept.
/// A rule set or config that does not parse leaves the docs alone and says so, since a broken
/// project file must not abort the rest of the install.
fn generate_docs(base: &Path) -> Result<()> {
    let loaded = RuleSet::load(&base.join(RULES_PATH)).and_then(|rules| Ok((rules, HarnessConfig::load(&base.join(CONFIG_PATH))?)));
    let (ruleset, config) = match loaded {
        Ok(loaded) => loaded,
        Err(error) => {
            println!("  skip   CLAUDE.md, AGENTS.md ({error:#}); fix it and run 'swe-harness rules compile'");
            return Ok(());
        }
    };
    for (name, content) in compile::documents(&ruleset, &config) {
        let path = base.join(name);
        let existing = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
        };
        match existing {
            None => write_if_absent(base, name, &content)?,
            Some(text) if text == content => println!("  skip   {name} (current)"),
            Some(text) if compile::is_generated(&text) => {
                std::fs::write(&path, &content).with_context(|| format!("writing {}", path.display()))?;
                println!("  update {name} (regenerated from {RULES_PATH})");
            }
            Some(_) => println!("  keep   {name} (hand-written; move custom rules into a [docs] append file, then run 'swe-harness rules compile')"),
        }
    }
    Ok(())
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
                "  merge  .claude/settings.json (+{} hook(s), {} hook entry/entries updated, existing settings kept)",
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

    #[test]
    fn template_action_upgrades_only_untouched_shipped_copies() {
        let old_shipped = |bytes: &[u8]| bytes == b"old default";
        assert_eq!(template_action(true, None, "new", old_shipped), TemplateAction::WriteIfAbsent);
        assert_eq!(template_action(true, Some(b"new\r\n"), "new\n", old_shipped), TemplateAction::Current);
        assert_eq!(template_action(true, Some(b"old default"), "new", old_shipped), TemplateAction::Upgrade);
        assert_eq!(template_action(true, Some(b"my edits"), "new", old_shipped), TemplateAction::Keep);
        // Project data is never replaced, whatever it contains.
        assert_eq!(template_action(false, Some(b"old default"), "new", old_shipped), TemplateAction::WriteIfAbsent);
    }

    #[test]
    fn rerunning_init_keeps_customized_files_and_regenerates_only_generated_docs() {
        let dir = temp_dir("upgrade");
        run(&InitArgs { dir: dir.clone() }).expect("first init");
        // Customize the config, hand-write one doc, and stale the other generated doc.
        let config = std::fs::read_to_string(dir.join(CONFIG_PATH)).expect("read config") + "\n# project edit\n";
        std::fs::write(dir.join(CONFIG_PATH), &config).expect("edit config");
        std::fs::write(dir.join("AGENTS.md"), "# hand-written\n").expect("hand-write doc");
        let generated = std::fs::read_to_string(dir.join("CLAUDE.md")).expect("read doc");
        std::fs::write(dir.join("CLAUDE.md"), format!("{generated}\nstale tail\n")).expect("stale doc");
        run(&InitArgs { dir: dir.clone() }).expect("second init");
        assert_eq!(std::fs::read_to_string(dir.join(CONFIG_PATH)).expect("read config"), config);
        assert_eq!(std::fs::read_to_string(dir.join("AGENTS.md")).expect("read doc"), "# hand-written\n");
        assert_eq!(std::fs::read_to_string(dir.join("CLAUDE.md")).expect("read doc"), generated);
        // A [docs] append file is found relative to the target repo, not the caller's directory.
        std::fs::write(dir.join("facts.md"), "## Project facts\nunique-fact-marker\n").expect("write facts");
        std::fs::write(dir.join(CONFIG_PATH), format!("{config}\n[docs]\nappend = [\"facts.md\"]\n")).expect("append config");
        run(&InitArgs { dir: dir.clone() }).expect("third init");
        assert!(std::fs::read_to_string(dir.join("CLAUDE.md")).expect("read doc").contains("unique-fact-marker"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_rules_note_names_absent_defaults() {
        assert_eq!(missing_rules_note(RULES.as_bytes()), "");
        let note = missing_rules_note(b"[[rule]]\nid = \"only\"\ntitle = \"t\"\ntier = \"flag\"\nsurface = \"edit\"\nlanguages = [\"*\"]\nstatement = \"s\"\nrationale = \"r\"\n");
        assert!(note.contains("offload_mechanical"), "{note}");
        assert!(missing_rules_note(b"not [toml").contains("could not be compared"));
    }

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
