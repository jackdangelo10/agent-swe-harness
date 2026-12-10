//! The verification gate: sealing agent verdicts over the change set.
//!
//! The harness forces Claude to spend dedicated verification agents on every change. This
//! module owns the verdicts and the gate: it reads the change-set fingerprint from the
//! `ledger` submodule, stores the per-principle verdicts the agents produce, and reports
//! whether a fresh passing record exists. The `Stop` hook reads this gate to decide whether
//! Claude may finish, which is what turns the verification protocol from advice into
//! enforcement.

use std::io::Read;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::cli::{VerifyArgs, VerifyCommand};
use crate::config::HarnessConfig;

mod agent;
mod dimensions;
mod lane;
mod ledger;
mod run;
mod review_plan;

pub use agent::Sandbox;
pub use lane::{merge_gate, seal_lane};
pub use ledger::{changed_files, record_session_baseline, record_shell_changes, record_touched, touched_files};
use ledger::{clear_ledger, fingerprint, CLEAN};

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
    /// Whether the harness produced these verdicts itself (`verify run`) rather than accepting a
    /// manual paste. The strict gate honors only an attested record.
    #[serde(default)]
    pub attested: bool,
    /// Every principle's verdict, as an array of tables in the record file.
    #[serde(default, rename = "principle")]
    pub principles: Vec<PrincipleVerdict>,
}

/// The gate's reading for the current change set.
#[derive(Debug, PartialEq, Eq)]
pub enum Gate {
    /// No touched files: nothing to verify.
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
    // The workspace directory anchors where the ledger and verdict records live.
    let config = HarnessConfig::load(&args.config)?;
    let workspace = config.workspace.dir.as_str();
    match &args.command {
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
        VerifyCommand::Run => run::run(workspace, &config),
        VerifyCommand::Lane { reference, waive } => run::lane(workspace, &config, reference, waive.as_deref()),
    }
}

/// The tip SHA of a ref only when it is a local branch (`refs/heads/<ref>`) in `repo`, else `None`.
///
/// Shared by `verify lane` (which requires the branch) and the merge gate (which skips a ref that
/// is not a local branch), so both resolve a lane the same way.
fn local_branch_sha(reference: &str, repo: &std::path::Path) -> Option<String> {
    let output = std::process::Command::new("git")
        .current_dir(repo)
        .args(["rev-parse", "--verify", "--quiet", &format!("refs/heads/{reference}")])
        .output()
        .ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Read the gate reading for the current change set under `workspace`.
pub fn gate(workspace: &str) -> Gate {
    let current = fingerprint(workspace);
    // A clean change set has nothing to verify.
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
    // The main gate is trusted-optional: a passing record satisfies it whether it was produced by
    // `verify run` (attested) or sealed from the swe-verify skill's agents. The merge gate keeps
    // the attestation requirement itself (see `lane_gate`), where unseen lane changes enter main.
    match record.verdict {
        Verdict::Pass => Gate::Pass,
        Verdict::Blocked => Gate::Blocked,
        Verdict::Fail => Gate::Fail,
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
    // A manual paste is not attested: the strict gate will not honor it.
    let verdict = seal_verdicts(workspace, &principles, false)?;
    println!("sealed: {}", verdict.label());
    Ok(verdict == Verdict::Pass)
}

/// Seal verdicts the harness produced itself into an attested record, for `verify run`.
pub fn seal_attested(workspace: &str, principles: &[PrincipleVerdict]) -> Result<Verdict> {
    seal_verdicts(workspace, principles, true)
}

/// Seal the given verdicts into a record, clearing the ledger on a pass.
///
/// A passing verdict retires the touched files, so the next edits start a fresh change set;
/// a fail or blocked keeps the ledger, so the fix (or the user's decision) must be
/// re-verified. Split from `seal` so the record-and-clear policy is testable without stdin.
fn seal_verdicts(workspace: &str, principles: &[PrincipleVerdict], attested: bool) -> Result<Verdict> {
    // The overall verdict is the worst of the per-principle verdicts.
    let verdict = worst_verdict(principles);
    let record = Record {
        fingerprint: fingerprint(workspace),
        verdict,
        sealed_at: now(),
        attested,
        principles: principles.to_vec(),
    };
    // Write the record under the workspace, creating the directory as needed.
    let dir = PathBuf::from(workspace).join("verification");
    std::fs::create_dir_all(&dir).context("creating verification directory")?;
    let text = toml::to_string_pretty(&record).context("serializing verdict record")?;
    std::fs::write(record_path(workspace), text).context("writing verdict record")?;
    // Retire the ledger only on a pass.
    if verdict == Verdict::Pass {
        clear_ledger(workspace)?;
    }
    Ok(verdict)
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

/// Run a git command in `dir`, for tests across the verify submodules.
#[cfg(test)]
pub(crate) fn git_in(dir: &std::path::Path, args: &[&str]) {
    std::process::Command::new("git").current_dir(dir).args(args).output().expect("git");
}

/// Initialize a throwaway git repo at `dir` with one commit, for tests across the verify submodules.
#[cfg(test)]
pub(crate) fn init_test_repo(dir: &std::path::Path) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).expect("mkdir");
    git_in(dir, &["init", "-q"]);
    git_in(dir, &["config", "user.email", "t@t.t"]);
    git_in(dir, &["config", "user.name", "t"]);
    std::fs::write(dir.join("f.txt"), "base").expect("write");
    git_in(dir, &["add", "-A"]);
    git_in(dir, &["commit", "-qm", "base"]);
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
        Record { fingerprint: fingerprint.to_string(), verdict, sealed_at: 0, attested: true, principles: Vec::new() }
    }

    /// A unique, freshly created temp directory for a test.
    fn temp_dir(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("swe-harness-seal-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// A passing seal clears the ledger; a fail keeps it for re-verification.
    #[test]
    fn seal_clears_ledger_only_on_pass() {
        let root = temp_dir("clear");
        let workspace = root.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        let file = root.join("x.rs");
        std::fs::write(&file, "x").expect("write");
        record_touched(workspace, file.to_str().unwrap()).expect("record");
        // A failing seal keeps the ledger.
        seal_verdicts(workspace, &[verdict("a", Verdict::Fail)], true).expect("seal fail");
        assert_eq!(changed_files(workspace).len(), 1, "fail keeps the ledger");
        // A passing seal clears it.
        seal_verdicts(workspace, &[verdict("a", Verdict::Pass)], true).expect("seal pass");
        assert!(changed_files(workspace).is_empty(), "pass clears the ledger");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A manual seal is unattested; `seal_attested` (what `verify run` uses) marks it attested.
    #[test]
    fn attestation_marks_the_record_source() {
        let root = temp_dir("attest");
        let workspace = root.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        // A manual seal records attested = false.
        seal_verdicts(workspace, &[verdict("a", Verdict::Pass)], false).expect("manual seal");
        assert!(!load_record(workspace).expect("record").attested, "a manual seal is not attested");
        // The harness path records attested = true.
        seal_attested(workspace, &[verdict("a", Verdict::Pass)]).expect("attested seal");
        assert!(load_record(workspace).expect("record").attested, "verify run's seal is attested");
        let _ = std::fs::remove_dir_all(&root);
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
        // A matching, attested record maps its verdict onto the gate.
        assert_eq!(gate_from_record(Some(&record("abc", Verdict::Pass)), "abc"), Gate::Pass);
        assert_eq!(gate_from_record(Some(&record("abc", Verdict::Fail)), "abc"), Gate::Fail);
        assert_eq!(gate_from_record(Some(&record("abc", Verdict::Blocked)), "abc"), Gate::Blocked);
    }

    /// The main gate is trusted-optional: a passing record satisfies it whether attested or not.
    #[test]
    fn gate_accepts_unattested_record() {
        let mut unattested = record("abc", Verdict::Pass);
        unattested.attested = false;
        assert_eq!(gate_from_record(Some(&unattested), "abc"), Gate::Pass);
    }
}
