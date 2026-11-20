//! The change set and its fingerprint: the touched-files ledger behind the gate.
//!
//! The gate is scoped to the files the agent edited this session, not the whole uncommitted
//! tree. The PostToolUse hook records each edited path here via `record_touched`, and the
//! gate fingerprints those files' current contents. Pre-existing dirty files and tool-written
//! scaffolding (such as `swe-harness init`'s output) never enter the ledger, so they never
//! trip the gate.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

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

/// List the current change set: the touched files that still exist.
pub fn changed_files(workspace: &str) -> Vec<String> {
    let mut files: Vec<String> = read_ledger(workspace)
        .into_iter()
        .filter(|path| Path::new(path).exists())
        .collect();
    files.sort();
    files.dedup();
    files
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
