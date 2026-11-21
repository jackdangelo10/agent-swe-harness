//! Lane verification and the merge gate: gating a worktree lane before it merges into main.
//!
//! A lane (a subagent's worktree branch) is verified with `swe-harness verify lane <ref>`, which
//! seals an attested record keyed to the lane's tip SHA under `verification/lanes/`. The built-in
//! PreToolUse merge gate then denies `git merge <lane>` until a passing record for that exact tip
//! exists, so a rebase or amend (a new SHA) forces re-verification. Only local-branch lanes are
//! gated, not remote refs or non-merges.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{gate_from_record, local_branch_sha, now, worst_verdict, Gate, PrincipleVerdict, Record, Verdict};

/// The path to a lane's verdict record, keyed to the lane tip SHA, under the workspace.
fn lane_record_path(workspace: &str, sha: &str) -> PathBuf {
    PathBuf::from(workspace).join("verification").join("lanes").join(format!("{sha}.toml"))
}

/// Seal a lane's verdicts into an attested record keyed to its tip SHA, for the merge gate.
pub fn seal_lane(workspace: &str, sha: &str, principles: &[PrincipleVerdict]) -> Result<Verdict> {
    let verdict = worst_verdict(principles);
    let record = Record { fingerprint: sha.to_string(), verdict, sealed_at: now(), attested: true, principles: principles.to_vec() };
    let path = lane_record_path(workspace, sha);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("creating the lanes directory")?;
    }
    let text = toml::to_string_pretty(&record).context("serializing lane record")?;
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    Ok(verdict)
}

/// The gate reading for a lane at `sha`: `Pass` only for a passing, attested record at that tip.
///
/// The record is keyed to the tip SHA, so the shared `gate_from_record` (which checks the
/// fingerprint, attestation, and verdict) treats a rebase or amend (a new SHA) as Missing.
pub fn lane_gate(workspace: &str, sha: &str) -> Gate {
    let record = std::fs::read_to_string(lane_record_path(workspace, sha))
        .ok()
        .and_then(|text| toml::from_str::<Record>(&text).ok());
    // The merge gate stays strict: only an attested (verify lane) record admits a lane, even though
    // the main gate no longer requires attestation.
    if record.as_ref().map(|record| !record.attested).unwrap_or(false) {
        return Gate::Missing;
    }
    gate_from_record(record.as_ref(), sha)
}

/// A denial reason when `command` merges a lane with no passing verified record, else `None`.
///
/// Scans a `git merge` command for the refs it names, resolves each local branch to its tip SHA,
/// and requires a passing attested lane record for it. Non-branch refs are left to git.
pub fn merge_gate(command: &str, workspace: &str, repo_root: &Path) -> Option<String> {
    let (cwd, refs) = parse_merge(command)?;
    // Resolve lanes in the repo the merge targets: a `-C <path>` override, else the repo root the
    // hook runs in, so the gate and `verify lane` resolve the same branch in the same repo.
    let repo = cwd.map(PathBuf::from).unwrap_or_else(|| repo_root.to_path_buf());
    for reference in refs {
        // Gate only a local branch (a lane). This skips remote-tracking refs (`origin/main`), tags,
        // raw SHAs, and the value of an option like `-m <msg>`, which are not lanes to verify.
        let sha = match local_branch_sha(&reference, &repo) {
            Some(sha) => sha,
            None => continue,
        };
        if let Some(reason) = lane_denial(&reference, &sha, workspace) {
            return Some(reason);
        }
    }
    None
}

/// A denial reason when the lane at `sha` has no passing verified record, else `None`. Pure given
/// the resolved SHA, so the gate's pass/deny decision is testable without a git repo.
fn lane_denial(reference: &str, sha: &str, workspace: &str) -> Option<String> {
    if lane_gate(workspace, sha) == Gate::Pass {
        return None;
    }
    let short = sha.get(..12).unwrap_or(sha);
    Some(format!(
        "swe-harness: lane '{reference}' ({short}) is not verified. Run \
         `swe-harness verify lane {reference}`, then merge again - only an attested passing lane \
         record admits a merge."
    ))
}

/// The refs a `git merge` command names: the non-flag arguments after the `merge` subcommand.
///
/// The command is split on shell separators, and a segment counts only when it invokes `git` and
/// its subcommand (the first non-option token after `git`) is exactly `merge`. So a `merge` that is
/// an option value (`git log --grep merge main`) or inside an echo is not mistaken for a merge.
/// Empty for a non-merge or a flag-only merge (`git merge --abort`).
fn parse_merge(command: &str) -> Option<(Option<String>, Vec<String>)> {
    for segment in command.split(|character| matches!(character, '&' | ';' | '|' | '\n')) {
        let tokens: Vec<&str> = segment.split_whitespace().collect();
        if tokens.first() != Some(&"git") {
            continue;
        }
        // Walk past git's global options to the subcommand, skipping the value of a value-taking
        // option (`git -C <repo> merge ...`) so it is not mistaken for the subcommand, and noting a
        // `-C` directory so the lane resolves in the repo the merge targets.
        let mut index = 1;
        let mut cwd = None;
        while index < tokens.len() {
            let token = tokens[index];
            if !token.starts_with('-') {
                break;
            }
            if token == "-C" {
                cwd = tokens.get(index + 1).map(|value| value.to_string());
            }
            index += if takes_value(token) { 2 } else { 1 };
        }
        if tokens.get(index) == Some(&"merge") {
            let refs = tokens[index + 1..].iter().filter(|token| !token.starts_with('-')).map(|token| token.to_string()).collect();
            return Some((cwd, refs));
        }
    }
    None
}

/// The refs a `git merge` command names, ignoring any `-C` override. A thin view over `parse_merge`
/// used by the parsing tests.
#[cfg(test)]
fn merge_refs(command: &str) -> Vec<String> {
    parse_merge(command).map(|(_, refs)| refs).unwrap_or_default()
}

/// Whether a git global option consumes the following token as its value (`-C <path>`), as opposed
/// to a flag or an attached `--opt=value`. Only the space-separated forms consume the next token.
fn takes_value(option: &str) -> bool {
    !option.contains('=') && matches!(option, "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace")
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::super::{git_in, init_test_repo};
    use super::*;

    /// A principle-verdict fixture with the given verdict and empty evidence.
    fn verdict(id: &str, verdict: Verdict) -> PrincipleVerdict {
        PrincipleVerdict { id: id.to_string(), verdict, evidence: String::new() }
    }

    /// A unique, freshly created temp directory for a test.
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("swe-harness-lane-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// A git repo at `dir` with one commit and a branch `lane` at HEAD.
    fn init_repo(dir: &Path) {
        init_test_repo(dir);
        git_in(dir, &["branch", "lane"]);
    }

    /// merge_refs pulls the branch from a git merge, and ignores non-merges and flag-only merges.
    #[test]
    fn merge_refs_extracts_the_branch() {
        assert_eq!(merge_refs("git merge --ff-only worktree-agent-x"), vec!["worktree-agent-x"]);
        assert_eq!(merge_refs("cd repo && git merge lane"), vec!["lane"], "a merge after cd still counts");
        assert_eq!(merge_refs("git -C /repo merge lane"), vec!["lane"], "a global -C option is skipped");
        assert_eq!(merge_refs("git -c user.name=x merge lane"), vec!["lane"], "a -c k=v value is skipped");
        assert!(merge_refs("git merge-base main x").is_empty(), "merge-base is not a merge");
        assert!(merge_refs("git merge --abort").is_empty(), "a flag-only merge names no ref");
        assert!(merge_refs("echo 'run git merge lane later'").is_empty(), "a merge inside echo is not a merge");
        assert!(merge_refs("git log --grep merge main").is_empty(), "merge as an option value is not the subcommand");
        assert!(merge_refs("ls -la").is_empty(), "not a git merge at all");
    }

    /// A sealed, attested lane record passes the lane gate; a missing, failing, or blocked one maps across.
    #[test]
    fn lane_gate_maps_the_record() {
        let root = temp_dir("gate");
        let workspace = root.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        let sha = "deadbeef";
        assert_eq!(lane_gate(workspace, sha), Gate::Missing);
        seal_lane(workspace, sha, &[verdict("a", Verdict::Pass)]).expect("seal pass");
        assert_eq!(lane_gate(workspace, sha), Gate::Pass);
        seal_lane(workspace, sha, &[verdict("a", Verdict::Fail)]).expect("seal fail");
        assert_eq!(lane_gate(workspace, sha), Gate::Fail);
        seal_lane(workspace, sha, &[verdict("a", Verdict::Blocked)]).expect("seal blocked");
        assert_eq!(lane_gate(workspace, sha), Gate::Blocked);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The merge gate stays strict: an unattested lane record does not admit the lane.
    #[test]
    fn lane_gate_rejects_an_unattested_record() {
        let root = temp_dir("unattested");
        let workspace = root.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        let sha = "beef";
        let path = lane_record_path(workspace, sha);
        std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
        let record = Record { fingerprint: sha.to_string(), verdict: Verdict::Pass, sealed_at: 0, attested: false, principles: Vec::new() };
        std::fs::write(&path, toml::to_string_pretty(&record).expect("toml")).expect("write");
        assert_eq!(lane_gate(workspace, sha), Gate::Missing);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// lane_denial denies a lane with no passing record and admits one with an attested pass.
    #[test]
    fn lane_denial_requires_a_verified_lane() {
        let root = temp_dir("denial");
        let workspace = root.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        let sha = "cafebabe";
        let reason = lane_denial("worktree-agent-x", sha, workspace).expect("deny");
        assert!(reason.contains("worktree-agent-x") && reason.contains("verify lane"));
        seal_lane(workspace, sha, &[verdict("a", Verdict::Pass)]).expect("seal");
        assert!(lane_denial("worktree-agent-x", sha, workspace).is_none(), "a verified lane is admitted");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The full merge gate denies a real unverified local branch and admits it once sealed.
    #[test]
    fn merge_denial_gates_a_real_branch() {
        let repo = temp_dir("merge");
        init_repo(&repo);
        let workspace = repo.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        let sha = String::from_utf8_lossy(
            &Command::new("git").current_dir(&repo).args(["rev-parse", "refs/heads/lane"]).output().expect("rev-parse").stdout,
        )
        .trim()
        .to_string();
        // Unverified local branch -> denied.
        assert!(merge_gate("git merge --ff-only lane", workspace, &repo).is_some());
        // A remote-looking ref is not a local branch -> not gated.
        assert!(merge_gate("git merge origin/main", workspace, &repo).is_none());
        // A `-C <repo>` override resolves the lane in that repo even from a wrong repo root.
        let via_c = format!("git -C {} merge --ff-only lane", repo.display());
        assert!(merge_gate(&via_c, workspace, Path::new("/nonexistent")).is_some());
        // Seal the lane -> admitted.
        seal_lane(workspace, &sha, &[verdict("a", Verdict::Pass)]).expect("seal");
        assert!(merge_gate("git merge --ff-only lane", workspace, &repo).is_none());
        let _ = std::fs::remove_dir_all(&repo);
    }
}
