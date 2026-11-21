//! The change set and its fingerprint: the ledger of source files changed this session.
//!
//! The gate is scoped to the source files the agent changed this session, not the whole
//! uncommitted tree. The PostToolUse edit hook records each edited path via `record_touched`,
//! and the PostToolUse Bash hook folds in shell edits via `record_shell_changes` (files git
//! reports dirty now but not at the session baseline captured by `record_session_baseline`).
//! Only source files count (`is_source`), so notes, docs, and config never trip the gate, and
//! pre-existing dirty files and tool-written scaffolding (such as `swe-harness init`'s output)
//! never enter it. The gate fingerprints the change set's current contents.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::lang::Language;

/// The sentinel fingerprint for a change set with nothing touched.
pub const CLEAN: &str = "clean";

/// The FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// The FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Fingerprint the change set: the files the agent has edited since the last verification.
///
/// Returns the `clean` sentinel when the agent has touched nothing (so a fresh or untouched
/// repo needs no verification), and a content hash of the touched files otherwise, so any
/// further edit invalidates it.
pub fn fingerprint(workspace: &str) -> String {
    // Collect the change material, then hash it unless nothing was touched.
    let material = change_material(workspace);
    if material.trim().is_empty() {
        // Nothing touched: the clean sentinel, which needs no verification.
        CLEAN.to_string()
    } else {
        // Any content hashes to a stable fingerprint for this exact state.
        fnv1a(&material)
    }
}

/// The path to the touched-files ledger under the workspace.
fn ledger_path(workspace: &str) -> PathBuf {
    PathBuf::from(workspace).join("verification").join("touched.txt")
}

/// Record a file the agent edited into the ledger, deduped.
///
/// Called by the PostToolUse hook on each edit. This is what scopes the change set to what
/// the agent actually changed, rather than the whole uncommitted tree. Edits to the
/// harness's own verification state are ignored, so the gate never tracks itself.
pub fn record_touched(workspace: &str, file: &str) -> Result<()> {
    // Never track the ledger or the verdict records themselves.
    if is_record_path(workspace, file) {
        return Ok(());
    }
    // Ensure the verification directory exists before appending.
    let dir = PathBuf::from(workspace).join("verification");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    // A file already in the ledger is not recorded twice.
    let mut entries = read_ledger(workspace);
    if entries.iter().any(|entry| entry == file) {
        return Ok(());
    }
    // Append the newly-touched file and write the ledger back.
    entries.push(file.to_string());
    let text = format!("{}\n", entries.join("\n"));
    std::fs::write(ledger_path(workspace), text)
        .with_context(|| format!("writing {}", ledger_path(workspace).display()))
}

/// Clear the ledger once its touched files have been verified.
pub fn clear_ledger(workspace: &str) -> Result<()> {
    let path = ledger_path(workspace);
    // Removing an absent ledger is a no-op; any other failure surfaces.
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("clearing {}", path.display())),
    }
}

/// Read the ledger's entries, or an empty list when it is absent.
///
/// A missing ledger means no edits have been recorded yet. A different read error on the
/// ledger (which lives in the harness's own workspace) is unexpected: it is reported to
/// stderr and treated as empty rather than failing the hook, since the next edit rewrites it.
fn read_ledger(workspace: &str) -> Vec<String> {
    let path = ledger_path(workspace);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            eprintln!("swe-harness: could not read ledger {}: {error}", path.display());
            return Vec::new();
        }
    };
    text.lines().filter(|line| !line.trim().is_empty()).map(str::to_string).collect()
}

/// List the current change set: the touched source files that still exist.
///
/// Only files the harness checks (a known source language) count, so a change touching only
/// notes, docs, or config produces an empty change set and needs no verification swarm.
pub fn changed_files(workspace: &str) -> Vec<String> {
    let mut files: Vec<String> = read_ledger(workspace)
        .into_iter()
        .filter(|path| Path::new(path).exists())
        .filter(|path| is_source(path))
        .collect();
    files.sort();
    files.dedup();
    files
}

/// Whether a path is a source file the harness checks (so it belongs in the verification gate).
fn is_source(path: &str) -> bool {
    Language::from_path(Path::new(path)).is_some()
}

/// Every file touched this session that still exists, source or not.
///
/// Unlike `changed_files` (the source-only gate scope), this is the full set the agents should
/// judge, so an accompanying ADR, brief, or config change is in the diff alongside the code.
pub fn touched_files(workspace: &str) -> Vec<String> {
    let mut files: Vec<String> =
        read_ledger(workspace).into_iter().filter(|path| Path::new(path).exists()).collect();
    files.sort();
    files.dedup();
    files
}

/// The path to the session's pre-existing-dirty snapshot under the workspace.
fn baseline_dirty_path(workspace: &str) -> PathBuf {
    PathBuf::from(workspace).join("verification").join("baseline_dirty.txt")
}

/// Snapshot the files already dirty in git at session start, so a later shell edit can be told
/// apart from pre-existing dirt. Write-if-absent, so a resume keeps the original baseline.
pub fn record_session_baseline(workspace: &str) -> Result<()> {
    let path = baseline_dirty_path(workspace);
    if path.exists() {
        return Ok(());
    }
    let dir = PathBuf::from(workspace).join("verification");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let text = format!("{}\n", git_status_paths().join("\n"));
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

/// The set of repo-relative paths that were already dirty at session start.
///
/// A missing baseline (no session-start snapshot yet) is an empty set. Any other read error is
/// reported and also treated as empty, so an unreadable baseline is never silently dropped.
fn baseline_dirty(workspace: &str) -> HashSet<String> {
    let path = baseline_dirty_path(workspace);
    match std::fs::read_to_string(&path) {
        Ok(text) => text.lines().filter(|line| !line.trim().is_empty()).map(str::to_string).collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => HashSet::new(),
        Err(error) => {
            eprintln!("swe-harness: could not read baseline {}: {error}", path.display());
            HashSet::new()
        }
    }
}

/// Record every source file dirty in git now but not dirty at session start - a shell edit the
/// edit-tool ledger would miss. Called by the post-bash hook after each shell command.
pub fn record_shell_changes(workspace: &str) -> Result<()> {
    let baseline = baseline_dirty(workspace);
    for rel in new_dirty(&git_status_paths(), &baseline) {
        // Record the absolute path, matching what the edit-tool hook stores.
        let abs = std::fs::canonicalize(&rel).map(|path| path.to_string_lossy().to_string()).unwrap_or(rel);
        record_touched(workspace, &abs)?;
    }
    Ok(())
}

/// The source files in `current` (git-dirty paths) that were not already dirty at session start.
fn new_dirty(current: &[String], baseline: &HashSet<String>) -> Vec<String> {
    current.iter().filter(|rel| !baseline.contains(rel.as_str()) && is_source(rel)).cloned().collect()
}

/// The repo-relative paths git reports as changed, or empty when git is unavailable or this is
/// not a repo. `--untracked-files=all` lists files inside a new directory individually, so a
/// source file a shell command creates there is seen rather than hidden behind the directory.
fn git_status_paths() -> Vec<String> {
    let output = match Command::new("git").args(["status", "--porcelain", "--untracked-files=all"]).output() {
        Ok(output) if output.status.success() => output.stdout,
        _ => return Vec::new(),
    };
    parse_porcelain(&String::from_utf8_lossy(&output))
}

/// Parse `git status --porcelain` v1 output into its paths. A rename entry contributes its
/// destination path.
fn parse_porcelain(text: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in text.lines() {
        // Each line is a two-char status, a space, then the path ("old -> new" for a rename).
        if line.len() < 4 {
            continue;
        }
        let rest = &line[3..];
        let path = rest.rsplit(" -> ").next().unwrap_or(rest);
        paths.push(path.trim().trim_matches('"').to_string());
    }
    paths
}

/// Assemble the material whose hash fingerprints the change set.
///
/// Concatenates each touched file's path and a hash of its current bytes, so the fingerprint
/// reflects exactly what the agent changed this session and nothing else in the working tree.
fn change_material(workspace: &str) -> String {
    let mut material = String::new();
    for path in changed_files(workspace) {
        material.push_str(&path);
        // Fold in a hash of the current bytes, so binary and non-UTF-8 files are handled.
        match std::fs::read(&path) {
            Ok(bytes) => material.push_str(&fnv1a_bytes(&bytes)),
            // A since-deleted file contributes only its path.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            // An existing but unreadable file contributes a marker, so its change is never
            // silently dropped from the fingerprint.
            Err(_) => material.push_str("<unreadable>"),
        }
    }
    material
}

/// Whether `path` is under the harness's own verification state in the workspace.
fn is_record_path(workspace: &str, path: &str) -> bool {
    // The ledger and verdict records live under `{workspace}/verification/`; `contains`
    // matches both absolute hook paths and repo-relative paths.
    let normalized = path.replace('\\', "/");
    normalized.contains(&format!("{workspace}/verification/"))
}

/// Hash a string with FNV-1a (64-bit) into a stable hex fingerprint.
fn fnv1a(data: &str) -> String {
    fnv1a_bytes(data.as_bytes())
}

/// Hash raw bytes with FNV-1a (64-bit) into a stable hex fingerprint.
fn fnv1a_bytes(data: &[u8]) -> String {
    // Fold each byte into the running hash.
    let mut hash = FNV_OFFSET;
    for &byte in data {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unique, freshly created temp directory for a test.
    fn temp_dir(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("swe-harness-ledger-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// The fingerprint hash is stable for equal input and differs for unequal input.
    #[test]
    fn fingerprint_is_stable_and_content_sensitive() {
        assert_eq!(fnv1a("abc"), fnv1a("abc"));
        assert_ne!(fnv1a("abc"), fnv1a("abd"));
    }

    /// Verification state under the workspace is excluded from the change set.
    #[test]
    fn record_paths_are_excluded_from_the_change_set() {
        assert!(is_record_path("ai_workspace", "ai_workspace/verification/latest.toml"));
        // Absolute paths (as the hook supplies) are matched too.
        assert!(is_record_path("ai_workspace", "/Users/x/proj/ai_workspace/verification/touched.txt"));
        assert!(!is_record_path("ai_workspace", "src/main.rs"));
        assert!(!is_record_path("ai_workspace", "ai_workspace/briefs/0001.md"));
    }

    /// The change set is scoped to touched files; other dirty files are excluded.
    #[test]
    fn ledger_scopes_change_set_to_touched_files() {
        let root = temp_dir("scope");
        let workspace = root.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        // Two real files; only one is touched by the agent.
        let touched = root.join("touched.rs");
        let untouched = root.join("untouched.rs");
        std::fs::write(&touched, "fn a() {}").expect("write touched");
        std::fs::write(&untouched, "fn b() {}").expect("write untouched");
        // Nothing touched yet: the change set is clean.
        assert_eq!(fingerprint(workspace), CLEAN);
        // Record one edit twice to confirm dedup.
        record_touched(workspace, touched.to_str().unwrap()).expect("record");
        record_touched(workspace, touched.to_str().unwrap()).expect("record again");
        let changed = changed_files(workspace);
        assert_eq!(changed.len(), 1, "only the touched file is in the change set");
        assert!(changed[0].contains("touched.rs"));
        assert!(!changed.iter().any(|path| path.contains("untouched.rs")));
        // The fingerprint is now non-clean; clearing the ledger returns it to clean.
        assert_ne!(fingerprint(workspace), CLEAN);
        clear_ledger(workspace).expect("clear");
        assert_eq!(fingerprint(workspace), CLEAN);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The change set excludes non-source files, so a notes-only change needs no swarm.
    #[test]
    fn changed_files_excludes_non_source() {
        let root = temp_dir("source");
        let workspace = root.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        let code = root.join("a.rs");
        let note = root.join("b.md");
        std::fs::write(&code, "fn a() {}").expect("write code");
        std::fs::write(&note, "# note").expect("write note");
        record_touched(workspace, code.to_str().unwrap()).expect("record code");
        record_touched(workspace, note.to_str().unwrap()).expect("record note");
        let changed = changed_files(workspace);
        assert_eq!(changed.len(), 1, "only the source file is in the change set");
        assert!(changed[0].contains("a.rs"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// new_dirty keeps source files not already dirty at session start, and drops the rest.
    #[test]
    fn new_dirty_excludes_baselined_and_non_source() {
        let baseline: HashSet<String> = ["old.gd".to_string()].into_iter().collect();
        let current = vec!["old.gd".to_string(), "new.rs".to_string(), "notes.md".to_string()];
        assert_eq!(new_dirty(&current, &baseline), vec!["new.rs"]);
    }

    /// The session baseline round-trips and is write-if-absent, so a resume keeps the original.
    #[test]
    fn session_baseline_is_write_if_absent() {
        let root = temp_dir("baseline");
        let workspace = root.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        // The first snapshot writes the baseline file.
        record_session_baseline(workspace).expect("first snapshot");
        assert!(baseline_dirty_path(workspace).exists());
        // Seed a known value, then a second snapshot must not overwrite it (resume keeps it).
        std::fs::write(baseline_dirty_path(workspace), "pre.gd\n").expect("seed");
        record_session_baseline(workspace).expect("second snapshot");
        assert!(baseline_dirty(workspace).contains("pre.gd"), "an existing baseline is kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Porcelain output parses to its paths; a rename yields its destination.
    #[test]
    fn parse_porcelain_handles_edits_and_renames() {
        let text = " M src/a.rs\n?? new.gd\nR  old.py -> src/new.py\n";
        let paths = parse_porcelain(text);
        assert_eq!(paths, vec!["src/a.rs", "new.gd", "src/new.py"]);
    }

    /// A deleted touched file drops from the change set, and record paths are never tracked.
    #[test]
    fn ledger_drops_deleted_and_ignores_record_paths() {
        let root = temp_dir("drop");
        let workspace = root.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        let file = root.join("gone.rs");
        std::fs::write(&file, "x").expect("write");
        record_touched(workspace, file.to_str().unwrap()).expect("record");
        assert_eq!(changed_files(workspace).len(), 1);
        // A path under the verification dir is the harness's own state, never tracked.
        record_touched(workspace, &format!("{workspace}/verification/latest.toml")).expect("record record-path");
        assert_eq!(changed_files(workspace).len(), 1, "record paths are not tracked");
        // Deleting the touched file removes it from the change set via the exists() filter.
        std::fs::remove_file(&file).expect("delete");
        assert!(changed_files(workspace).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
