//! The uninstall command: remove exactly what `init` installed.
//!
//! Reverses the hook merge (keeping the user's own hooks), removes the scaffold files and the
//! `.gitignore` lines init added, and prunes the directories that become empty. Generated
//! `CLAUDE.md`/`AGENTS.md` are removed only when they still carry the harness marker, so a
//! hand-written file that replaced the generated one is never deleted.

use std::path::Path;

use anyhow::{Context, Result};

use crate::cli::UninstallArgs;
use crate::commands::claude_settings;
use crate::commands::init::{managed_files, GITIGNORE_ENTRIES};

/// The marker a harness-generated agent doc carries; its absence means the file is hand-owned.
const GENERATED_MARKER: &str = "enforced by the harness";

/// The transient workspace directories init creates, removed whole.
const TRANSIENT_DIRS: &[&str] =
    &["ai_workspace/scratch", "ai_workspace/history", "ai_workspace/verification"];

/// Directories init may have created, pruned (in child-first order) only when empty.
const PRUNE_DIRS: &[&str] = &[
    ".claude/skills/swe-verify",
    ".claude/skills",
    ".claude/agents",
    "rules",
    "reviewer",
    "docs/glossary",
    "docs",
    "ai_workspace/adr",
    "ai_workspace/briefs",
    "ai_workspace/registry",
    "ai_workspace",
];

/// Remove what `init` installed from the target directory.
pub fn run(args: &UninstallArgs) -> Result<bool> {
    let base = &args.dir;
    // Reverse the hook merge in settings.json.
    uninstall_hooks(base)?;
    crate::commands::efficiency::uninstall(base)?;
    // Remove the scaffold files, guarding hand-owned agent docs.
    for relative in managed_files() {
        remove_managed(base, relative)?;
    }
    // Remove the transient workspace directories whole.
    for dir in TRANSIENT_DIRS {
        let path = base.join(dir);
        if path.exists() {
            std::fs::remove_dir_all(&path).with_context(|| format!("removing {}", path.display()))?;
            println!("  remove {dir}/");
        }
    }
    // Strip the gitignore lines init added.
    uninstall_gitignore(base)?;
    // Prune directories that are now empty (remove_dir only succeeds when empty).
    for dir in PRUNE_DIRS {
        if std::fs::remove_dir(base.join(dir)).is_ok() {
            println!("  prune  {dir}/");
        }
    }
    println!("uninstalled the harness from {}", base.display());
    Ok(true)
}

/// Remove the harness hooks from `.claude/settings.json`, keeping any other settings.
fn uninstall_hooks(base: &Path) -> Result<()> {
    let path = base.join(".claude/settings.json");
    if !path.exists() {
        return Ok(());
    }
    let existing = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    match claude_settings::remove(&existing) {
        Ok((_, 0)) => {}
        Ok((updated, count)) => {
            // A file left with only an empty object held nothing but harness hooks.
            if updated.trim() == "{}" {
                std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
                println!("  remove .claude/settings.json (was only harness hooks)");
            } else {
                std::fs::write(&path, updated).with_context(|| format!("writing {}", path.display()))?;
                println!("  update .claude/settings.json (-{count} hook(s), other settings kept)");
            }
        }
        Err(error) => println!("  skip   .claude/settings.json ({error})"),
    }
    Ok(())
}

/// Remove a managed file, keeping a hand-owned `CLAUDE.md`/`AGENTS.md`.
fn remove_managed(base: &Path, relative: &str) -> Result<()> {
    let path = base.join(relative);
    if !path.exists() {
        return Ok(());
    }
    // Only delete an agent doc that still looks harness-generated.
    if (relative == "CLAUDE.md" || relative == "AGENTS.md") && !is_generated(&path) {
        println!("  keep   {relative} (not harness-generated)");
        return Ok(());
    }
    std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
    println!("  remove {relative}");
    Ok(())
}

/// Whether an agent doc still carries the harness marker (so it is safe to remove).
fn is_generated(path: &Path) -> bool {
    std::fs::read_to_string(path).map(|text| text.contains(GENERATED_MARKER)).unwrap_or(false)
}

/// Remove the gitignore lines init added, and the file itself if nothing else remains.
fn uninstall_gitignore(base: &Path) -> Result<()> {
    let path = base.join(".gitignore");
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    // Keep every line that is not a harness entry or the harness section comment.
    let kept: Vec<&str> = existing
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            !GITIGNORE_ENTRIES.contains(&trimmed) && !trimmed.starts_with("# agent-swe-harness")
        })
        .collect();
    let body = kept.join("\n");
    let body = body.trim();
    if body.is_empty() {
        // Nothing of the user's remained: the file was only harness lines.
        std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
        println!("  remove .gitignore (was only harness entries)");
    } else {
        std::fs::write(&path, format!("{body}\n")).with_context(|| format!("writing {}", path.display()))?;
        println!("  update .gitignore (removed harness entries)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unique, freshly created temp directory for a test.
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("swe-harness-uninstall-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// remove_managed deletes a harness-generated doc but keeps a hand-written one.
    #[test]
    fn remove_managed_keeps_hand_written_docs() {
        let dir = temp_dir("guard");
        // A generated doc carries the marker; a hand-written one does not.
        std::fs::write(dir.join("CLAUDE.md"), "# rules\nThese rules are enforced by the harness.\n")
            .expect("write generated");
        std::fs::write(dir.join("AGENTS.md"), "# my own notes, hand-written\n").expect("write hand");
        remove_managed(&dir, "CLAUDE.md").expect("remove generated");
        remove_managed(&dir, "AGENTS.md").expect("keep hand-written");
        assert!(!dir.join("CLAUDE.md").exists(), "a generated doc is removed");
        assert!(dir.join("AGENTS.md").exists(), "a hand-written doc is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
