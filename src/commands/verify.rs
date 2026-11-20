//! The verification gate: fingerprinting the change set and sealing agent verdicts.
//!
//! The harness forces Claude to spend dedicated verification agents on every change. This
//! module is the bookkeeping behind that: it fingerprints the current uncommitted change
//! set, stores the per-principle verdicts the agents produce, and reports whether a fresh
//! passing record exists. The `Stop` hook reads this gate to decide whether Claude may
//! finish, which is what turns the verification protocol from advice into enforcement.

use std::io::Read;
use std::path::PathBuf;
use std::process::Command as Proc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::cli::{VerifyArgs, VerifyCommand};
use crate::config::HarnessConfig;

/// The sentinel fingerprint for a change set with no uncommitted content.
const CLEAN: &str = "clean";

/// The FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// The FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// The judgment a verification agent, or the gate, assigns to a principle or a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// The change obeys the principle.
    Pass,
    /// A concrete, fixable violation.
    Fail,
    /// An ambiguity that is the user's call, awaiting their decision.
    Blocked,
}

impl Verdict {
    /// A short lowercase label for display.
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail => "fail",
            Verdict::Blocked => "blocked",
        }
    }
}

/// One principle's verdict from its dedicated verification agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrincipleVerdict {
    /// The principle (rule id or dimension key) that was judged.
    pub id: String,
    /// The verdict for this principle.
    pub verdict: Verdict,
    /// A short, concrete justification the agent gave.
    pub evidence: String,
}

/// A sealed verification record for one change set.
#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
    /// The fingerprint of the change set this record verifies.
    pub fingerprint: String,
    /// The overall verdict across every principle.
    pub verdict: Verdict,
    /// Seconds since the Unix epoch when the record was sealed.
    pub sealed_at: u64,
    /// Every principle's verdict, as an array of tables in the record file.
    #[serde(default, rename = "principle")]
    pub principles: Vec<PrincipleVerdict>,
}

/// The gate's reading for the current change set.
#[derive(Debug, PartialEq, Eq)]
pub enum Gate {
    /// No uncommitted changes: nothing to verify.
    Clean,
    /// A fresh record passes: Claude may finish.
    Pass,
    /// A fresh record failed a principle: Claude must fix and re-verify.
    Fail,
    /// A fresh record is blocked on an ambiguity awaiting the user's decision.
    Blocked,
    /// No record, or the record is for a different (stale) change set.
    Missing,
}

impl Gate {
    /// A short lowercase label for display and hook output.
    pub fn label(&self) -> &'static str {
        match self {
            Gate::Clean => "clean",
            Gate::Pass => "pass",
            Gate::Fail => "fail",
            Gate::Blocked => "blocked",
            Gate::Missing => "unverified",
        }
    }
}

/// Dispatch a `verify` subcommand.
pub fn run(args: &VerifyArgs) -> Result<bool> {
    // The workspace directory anchors where verdict records live.
    let config = HarnessConfig::load(&args.config)?;
    let workspace = config.workspace.dir.as_str();
    match args.command {
        VerifyCommand::Fingerprint => {
            // Print the current change-set fingerprint for the skill to key on.
            println!("{}", fingerprint(workspace));
            Ok(true)
        }
        VerifyCommand::Changed => {
            // List each changed file so the verification agents know their scope.
            for path in changed_files(workspace) {
                println!("{path}");
            }
            Ok(true)
        }
        VerifyCommand::Status => {
            // Print the gate reading for a human or the Stop hook.
            println!("{}", gate(workspace).label());
            Ok(true)
        }
        VerifyCommand::Seal => seal(workspace),
    }
}

/// Fingerprint the current uncommitted change set, excluding the verification records.
///
/// Returns the `clean` sentinel when there is nothing uncommitted, so a committed tree
/// needs no verification, and a content hash otherwise so any further edit invalidates it.
/// The records under `{workspace}/verification/` are excluded so that sealing a verdict,
/// which writes a record, does not itself change the fingerprint it just sealed.
pub fn fingerprint(workspace: &str) -> String {
    // Collect the change material, then hash it unless the tree is clean.
    let material = change_material(workspace);
    if material.trim().is_empty() {
        // No uncommitted content: the clean sentinel, which needs no verification.
        CLEAN.to_string()
    } else {
        // Any content hashes to a stable fingerprint for this exact state.
        fnv1a(&material)
    }
}

/// Read the gate reading for the current change set under `workspace`.
pub fn gate(workspace: &str) -> Gate {
    let current = fingerprint(workspace);
    // A clean tree has nothing to verify.
    if current == CLEAN {
        return Gate::Clean;
    }
    // Map the stored record (if any) against the current fingerprint to a gate reading.
    gate_from_record(load_record(workspace).as_ref(), &current)
}

/// Decide the gate from a loaded record and the current fingerprint.
///
/// Pure and side-effect-free, so the stale-fingerprint and verdict-mapping logic is testable
/// without a working tree. A missing or stale record is `Missing`; otherwise the record's
/// verdict maps one-to-one onto the gate, checked exhaustively.
fn gate_from_record(record: Option<&Record>, current: &str) -> Gate {
    // Without a record for exactly this change set, the gate is unmet.
    let record = match record {
        Some(record) => record,
        None => return Gate::Missing,
    };
    // A record for a different change set is stale.
    if record.fingerprint != current {
        return Gate::Missing;
    }
    // The sealed verdict maps one-to-one onto the gate.
    match record.verdict {
        Verdict::Pass => Gate::Pass,
        Verdict::Blocked => Gate::Blocked,
        Verdict::Fail => Gate::Fail,
    }
}

/// List the files in the current uncommitted change set (tracked edits and new files).
fn changed_files(workspace: &str) -> Vec<String> {
    let mut files = Vec::new();
    // Tracked files that differ from HEAD.
    if let Some(list) = git(&["diff", "--name-only", "HEAD"]) {
        files.extend(list.lines().map(str::to_string));
    }
    // Untracked files that are not ignored.
    if let Some(list) = git(&["ls-files", "--others", "--exclude-standard"]) {
        files.extend(list.lines().map(str::to_string));
    }
    // The harness's own verdict records are not part of the change under review.
    files.retain(|path| !is_record_path(workspace, path));
    files.sort();
    files.dedup();
    files
}

/// Assemble the material whose hash fingerprints the change set.
///
/// Combines the diff of tracked files against HEAD with the path and content of every
/// untracked file, so both edits and new files change the fingerprint. Verdict records
/// under the workspace are skipped so the gate does not invalidate itself on seal.
fn change_material(workspace: &str) -> String {
    let mut material = String::new();
    // The tracked diff captures edits to committed files.
    if let Some(diff) = git(&["diff", "HEAD"]) {
        material.push_str(&diff);
    }
    // Untracked files are not in the diff, so fold in their path and content.
    if let Some(list) = git(&["ls-files", "--others", "--exclude-standard"]) {
        for path in list.lines() {
            // Skip the harness's own verdict records.
            if is_record_path(workspace, path) {
                continue;
            }
            material.push_str(path);
            if let Ok(content) = std::fs::read_to_string(path) {
                material.push_str(&content);
            }
        }
    }
    material
}

/// Whether `path` is one of the harness's verdict records under the workspace.
fn is_record_path(workspace: &str, path: &str) -> bool {
    // Records live under `{workspace}/verification/`; normalize separators for the match.
    let normalized = path.replace('\\', "/");
    normalized.starts_with(&format!("{workspace}/verification/"))
}

/// Run a git command, returning its stdout on success or `None` on any failure.
fn git(args: &[&str]) -> Option<String> {
    let output = Proc::new("git").args(args).output().ok()?;
    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        None
    }
}

/// Seal the per-principle verdicts read as JSON from stdin into a record.
///
/// Returns `Ok(true)` only when the overall verdict is `pass`, so scripts can branch on it.
fn seal(workspace: &str) -> Result<bool> {
    // Read the agents' verdicts as a JSON array from stdin.
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .context("reading verdicts from stdin")?;
    let principles: Vec<PrincipleVerdict> =
        serde_json::from_str(&input).context("parsing verdict JSON array")?;
    // The overall verdict is the worst of the per-principle verdicts.
    let verdict = worst_verdict(&principles);
    let record = Record {
        fingerprint: fingerprint(workspace),
        verdict,
        sealed_at: now(),
        principles,
    };
    // Write the record under the workspace, creating the directory as needed.
    let dir = PathBuf::from(workspace).join("verification");
    std::fs::create_dir_all(&dir).context("creating verification directory")?;
    let text = toml::to_string_pretty(&record).context("serializing verdict record")?;
    std::fs::write(record_path(workspace), text).context("writing verdict record")?;
    println!("sealed: {}", verdict.label());
    Ok(verdict == Verdict::Pass)
}

/// Reduce per-principle verdicts to the single worst one: any fail dominates, then blocked.
fn worst_verdict(principles: &[PrincipleVerdict]) -> Verdict {
    // A single fixable failure fails the whole change.
    if principles.iter().any(|p| p.verdict == Verdict::Fail) {
        Verdict::Fail
    // Otherwise an unresolved ambiguity holds the change for the user.
    } else if principles.iter().any(|p| p.verdict == Verdict::Blocked) {
        Verdict::Blocked
    // With neither, every principle passed.
    } else {
        Verdict::Pass
    }
}

/// The path to the single latest verdict record under `workspace`.
fn record_path(workspace: &str) -> PathBuf {
    PathBuf::from(workspace).join("verification").join("latest.toml")
}

/// Load the latest verdict record, if one is present and parses.
fn load_record(workspace: &str) -> Option<Record> {
    let text = std::fs::read_to_string(record_path(workspace)).ok()?;
    toml::from_str(&text).ok()
}

/// Seconds since the Unix epoch, or zero if the clock is before it.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Hash a string with FNV-1a (64-bit) into a stable hex fingerprint.
fn fnv1a(data: &str) -> String {
    // Fold each byte into the running hash.
    let mut hash = FNV_OFFSET;
    for byte in data.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A principle-verdict fixture with the given verdict and empty evidence.
    fn verdict(id: &str, verdict: Verdict) -> PrincipleVerdict {
        PrincipleVerdict { id: id.to_string(), verdict, evidence: String::new() }
    }

    /// A sealed-record fixture at `fingerprint` with the given overall verdict.
    fn record(fingerprint: &str, verdict: Verdict) -> Record {
        Record { fingerprint: fingerprint.to_string(), verdict, sealed_at: 0, principles: Vec::new() }
    }

    /// The fingerprint hash is stable for equal input and differs for unequal input.
    #[test]
    fn fingerprint_is_stable_and_content_sensitive() {
        assert_eq!(fnv1a("abc"), fnv1a("abc"));
        assert_ne!(fnv1a("abc"), fnv1a("abd"));
    }

    /// Verdict records under the workspace are excluded from the change set.
    #[test]
    fn record_paths_are_excluded_from_the_change_set() {
        assert!(is_record_path("ai_workspace", "ai_workspace/verification/latest.toml"));
        assert!(!is_record_path("ai_workspace", "src/main.rs"));
        assert!(!is_record_path("ai_workspace", "ai_workspace/briefs/0001.md"));
    }

    /// The overall verdict is the worst of the per-principle verdicts.
    #[test]
    fn worst_verdict_dominates() {
        // A single fail dominates a mix.
        let mixed = vec![verdict("a", Verdict::Pass), verdict("b", Verdict::Fail), verdict("c", Verdict::Blocked)];
        assert_eq!(worst_verdict(&mixed), Verdict::Fail);
        // Blocked dominates pass when there is no fail.
        let blocked = vec![verdict("a", Verdict::Pass), verdict("c", Verdict::Blocked)];
        assert_eq!(worst_verdict(&blocked), Verdict::Blocked);
        // All pass is a pass.
        assert_eq!(worst_verdict(&[verdict("a", Verdict::Pass)]), Verdict::Pass);
    }

    /// The gate is Missing without a record or on a stale fingerprint, else maps the verdict.
    #[test]
    fn gate_maps_record_to_reading() {
        // No record at all is Missing.
        assert_eq!(gate_from_record(None, "abc"), Gate::Missing);
        // A record for a different fingerprint is stale, so Missing.
        assert_eq!(gate_from_record(Some(&record("old", Verdict::Pass)), "new"), Gate::Missing);
        // A matching record maps its verdict onto the gate.
        assert_eq!(gate_from_record(Some(&record("abc", Verdict::Pass)), "abc"), Gate::Pass);
        assert_eq!(gate_from_record(Some(&record("abc", Verdict::Fail)), "abc"), Gate::Fail);
        assert_eq!(gate_from_record(Some(&record("abc", Verdict::Blocked)), "abc"), Gate::Blocked);
    }
}
