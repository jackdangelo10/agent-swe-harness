//! `swe-harness verify run`: the harness spawns the verification swarm itself.
//!
//! Instead of the orchestrating model pasting verdicts into `verify seal`, this runs one headless
//! `claude -p` agent per judgment dimension over the current change set, parses each verdict, and
//! seals an ATTESTED record. The verdict text never passes through the orchestrating model, which
//! is what the strict gate requires.
//!
//! Each agent runs with its working directory set to an isolated, empty temp directory: it judges
//! the diff carried in its prompt and has no repository and no `.claude` hooks to reach, so a
//! verification agent can never edit the repo, clear the ledger, or recursively trip the gate.
//! Dimensions the deterministic checker already proves are auto-passed when `check --changed` is
//! clean; any agent error fails the whole run, so a strict gate never seals a partial result.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

use anyhow::{bail, Context, Result};

use crate::config::HarnessConfig;

use super::agent::{self, Sandbox};
use super::dimensions::{self, Dimension};
use super::{changed_files, seal_attested, seal_lane, touched_files, PrincipleVerdict, Verdict};

/// The canonical dimension file, relative to the repo root.
const DIMENSIONS_PATH: &str = "rules/verify_dimensions.toml";

/// Run the harness-driven swarm over the current change set and seal an attested record.
///
/// Returns `Ok(true)` only when every dimension passes, so the Stop gate and scripts can branch.
pub fn run(workspace: &str, config: &HarnessConfig) -> Result<bool> {
    // A clean change set has nothing to verify; the gate reads it as clean already.
    let changed = changed_files(workspace);
    if changed.is_empty() {
        println!("verify run: clean change set, nothing to verify");
        return Ok(true);
    }
    // Give each agent the concrete diff of everything touched this session (code plus any
    // accompanying ADR, brief, or config), and size the fan-out from the source change.
    let diff = git_diff(&touched_files(workspace), config.repo_root())?;
    let (files, lines) = change_size(&changed)?;
    // The deterministic checker already proves some dimensions when `check --changed` is clean.
    let check_clean = config.verify.skip_deterministically_confirmed && deterministic_check_clean()?;
    let verdicts = judge(&diff, files, lines, config, check_clean)?;
    // Seal the attested record and report the outcome.
    let verdict = seal_attested(workspace, &verdicts)?;
    println!("verify run: sealed {} across {} dimensions", verdict.label(), verdicts.len());
    report_non_passing(&verdicts);
    Ok(verdict == Verdict::Pass)
}

/// Verify a lane's incoming changes and seal a lane record keyed to its tip, for the merge gate.
///
/// The record is keyed to the lane's tip SHA, so rebasing or amending the lane (a new SHA) leaves
/// the merge gate with no record and forces re-verification. The lane's files are not in the main
/// ledger, so every dimension is judged (no deterministic-skip).
pub fn lane(workspace: &str, config: &HarnessConfig, reference: &str, waive: Option<&str>) -> Result<bool> {
    // A sanctioned override: seal the lane passed without the swarm, recording the reason in the
    // lane record so the waiver is auditable, for a change the gate will not converge on.
    if let Some(reason) = waive {
        let sha = git_rev_parse(reference, config.repo_root())?;
        seal_lane(workspace, &sha, &[PrincipleVerdict { id: "waived".to_string(), verdict: Verdict::Pass, evidence: reason.to_string() }])?;
        println!("verify lane {reference}: WAIVED - {reason}");
        return Ok(true);
    }
    lane_with(workspace, config, reference, judge)
}

/// The short name of the branch currently checked out in `repo` (or `HEAD` when detached).
fn git_current_branch(repo: &Path) -> Result<String> {
    let output = Command::new("git").current_dir(repo).args(["rev-parse", "--abbrev-ref", "HEAD"]).output().context("running git rev-parse --abbrev-ref HEAD")?;
    if !output.status.success() {
        bail!("could not resolve the current branch");
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// `lane` with the judging step injected, so the non-empty orchestration is testable without
/// spawning the real swarm.
fn lane_with(
    workspace: &str,
    config: &HarnessConfig,
    reference: &str,
    judge_fn: impl Fn(&str, usize, usize, &HarnessConfig, bool) -> Result<Vec<PrincipleVerdict>>,
) -> Result<bool> {
    let repo = config.repo_root();
    let sha = git_rev_parse(reference, repo)?;
    // Guard against a false pass: run from inside the lane's own worktree, `git diff HEAD...<ref>`
    // compares the branch against itself and seals an empty pass. If the lane branch IS the branch
    // checked out here, refuse - verify lane belongs in the checkout you will merge into.
    if git_current_branch(repo)? == reference {
        bail!("verify lane: you are on the lane branch '{reference}' - run it from the checkout you will merge INTO, not the lane's own worktree. Use --waive \"<reason>\" to override deliberately.");
    }
    let diff = lane_diff(reference, repo)?;
    if diff.trim().is_empty() {
        // An empty lane has nothing to fail; seal a passing record so the merge gate admits it
        // rather than looping (deny -> verify -> deny). lane_diff has already confirmed git
        // succeeded, so this is a genuinely empty diff, not a hidden git failure.
        seal_lane(workspace, &sha, &[])?;
        println!("verify lane: {reference} brings no changes; sealed pass");
        return Ok(true);
    }
    // Fold in the working-tree durable records (ADR, registry, briefs) so the lane's extensibility
    // and registry dimensions see them: the branch-range diff above would miss a record that lives
    // in the working tree rather than on the lane's commits.
    let records = diff_of(&record_paths(), repo).unwrap_or_default();
    let full = format!("{diff}\n{records}");
    let (files, lines) = lane_size(reference, repo)?;
    let verdicts = judge_fn(&full, files, lines, config, false)?;
    let verdict = seal_lane(workspace, &sha, &verdicts)?;
    let short = sha.get(..12).unwrap_or(&sha);
    println!("verify lane {reference} ({short}): sealed {} across {} dimensions", verdict.label(), verdicts.len());
    report_non_passing(&verdicts);
    Ok(verdict == Verdict::Pass)
}

/// Judge a diff across the dimensions and return the verdicts, auto-passing the deterministically
/// confirmed ones when `check_clean` is set. Shared by `verify run` and `verify lane`.
fn judge(diff: &str, files: usize, lines: usize, config: &HarnessConfig, check_clean: bool) -> Result<Vec<PrincipleVerdict>> {
    let dims = dimensions::load(Path::new(DIMENSIONS_PATH))?;
    let (confirmed, to_judge): (Vec<&Dimension>, Vec<&Dimension>) =
        dims.iter().partition(|dim| check_clean && dim.deterministically_confirmed);
    // Cluster the dimensions by change size and judge each cluster with a sandboxed agent.
    let clusters = cluster_dimensions(&to_judge, files, lines, config);
    let sandbox = Sandbox::create()?;
    let mut verdicts = run_clusters(&clusters, diff, config, sandbox.path())?;
    // Record an auto-pass for every dimension the mechanical check already proved.
    for dim in confirmed {
        verdicts.push(PrincipleVerdict {
            id: dim.id.clone(),
            verdict: Verdict::Pass,
            evidence: "deterministic check passed clean".to_string(),
        });
    }
    Ok(verdicts)
}

/// The tip SHA of the local branch `reference` in `repo`, via the resolver the merge gate also
/// uses, so a lane sealed here and the gate's lookup resolve the same branch object.
fn git_rev_parse(reference: &str, repo: &Path) -> Result<String> {
    super::local_branch_sha(reference, repo).with_context(|| format!("could not resolve local branch {reference}"))
}

/// The incoming diff a merge of `reference` would bring: its changes since its merge-base with HEAD.
///
/// A git failure (for example no merge base) is an error, never an empty diff, so the empty-diff
/// path can safely treat emptiness as "nothing to verify".
fn lane_diff(reference: &str, repo: &Path) -> Result<String> {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["diff", &format!("HEAD...{reference}")])
        .output()
        .context("running git diff for the lane")?;
    if !output.status.success() {
        bail!("git diff failed for lane {reference}");
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// The lane's incoming size (files, lines) from `git diff HEAD...<ref> --numstat`.
fn lane_size(reference: &str, repo: &Path) -> Result<(usize, usize)> {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["diff", &format!("HEAD...{reference}"), "--numstat"])
        .output()
        .context("running git diff --numstat for the lane")?;
    if !output.status.success() {
        bail!("git diff --numstat failed for lane {reference}");
    }
    Ok(count_numstat(&String::from_utf8_lossy(&output.stdout)))
}

/// Print each non-passing verdict so the agent or user sees what to fix.
fn report_non_passing(verdicts: &[PrincipleVerdict]) {
    for verdict in verdicts.iter().filter(|verdict| verdict.verdict != Verdict::Pass) {
        println!("  {} [{}] {}", verdict.verdict.label(), verdict.id, verdict.evidence);
    }
}

/// The diff the agents judge: the touched files plus the durable workspace records, against HEAD.
fn git_diff(touched: &[String], repo: &Path) -> Result<String> {
    diff_of(&diff_paths(touched), repo)
}

/// The working-tree diff of `paths` in `repo` against HEAD, never mutating the index.
///
/// Tracked changes come from `git diff HEAD`; each untracked (not gitignored) new file is shown as
/// an addition via `git diff --no-index /dev/null <file>`, so a brand-new file - like a new ADR -
/// is judged rather than invisible. A missing path simply matches nothing, so a repo without one of
/// the record dirs is handled, not errored.
fn diff_of(paths: &[String], repo: &Path) -> Result<String> {
    // Drop any path outside the work tree first: git aborts the whole `diff` command on a single
    // out-of-tree pathspec, and the session touches files beyond the repo (the auto-memory note,
    // scratch files). Without this the gate can never verify and the Stop hook wedges the session.
    let paths = paths_in_work_tree(paths, repo);
    if paths.is_empty() {
        return Ok(String::new());
    }
    let mut out = String::new();
    // Tracked modifications across the paths.
    let tracked = Command::new("git").current_dir(repo).args(["diff", "HEAD", "--"]).args(&paths).output().context("running git diff")?;
    if !tracked.status.success() {
        bail!("git diff HEAD failed: {}", String::from_utf8_lossy(&tracked.stderr).trim());
    }
    out.push_str(&String::from_utf8_lossy(&tracked.stdout));
    // New (untracked, not gitignored) files under the paths, each shown as an addition.
    let listed = Command::new("git").current_dir(repo).args(["ls-files", "--others", "--exclude-standard", "--"]).args(&paths).output().context("listing untracked files")?;
    for file in String::from_utf8_lossy(&listed.stdout).lines() {
        // --no-index exits non-zero when the files differ (always, vs /dev/null), so take stdout as-is.
        if let Ok(added) = Command::new("git").current_dir(repo).args(["diff", "--no-index", "--", "/dev/null", file]).output() {
            out.push_str(&String::from_utf8_lossy(&added.stdout));
        }
    }
    Ok(out)
}

/// Keep only the paths that live inside `repo`'s git work tree, so `git diff` is never handed an
/// out-of-tree pathspec (which would abort the whole command). When the repo root cannot be
/// resolved (not a git repo), the paths are left as-is for git to handle.
fn paths_in_work_tree(paths: &[String], repo: &Path) -> Vec<String> {
    let root = match work_tree_root(repo).and_then(|root| std::fs::canonicalize(root).ok()) {
        Some(root) => root,
        None => return paths.to_vec(),
    };
    paths.iter().filter(|path| resolves_under(path, repo, &root)).cloned().collect()
}

/// The absolute work-tree root of `repo`, or `None` when it is not a git repo.
fn work_tree_root(repo: &Path) -> Option<PathBuf> {
    let output = Command::new("git").current_dir(repo).args(["rev-parse", "--show-toplevel"]).output().ok()?;
    output.status.success().then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()))
}

/// Whether `path` (relative to `repo`, or absolute) resolves to somewhere under `root`.
///
/// Checks the longest existing ancestor, so a deleted or not-yet-created in-repo file still counts,
/// and a `..` path that escapes the repo (or an absolute path outside it) is excluded.
fn resolves_under(path: &str, repo: &Path, root: &Path) -> bool {
    let candidate = if Path::new(path).is_absolute() { PathBuf::from(path) } else { repo.join(path) };
    canonical_existing_ancestor(&candidate).map(|ancestor| ancestor.starts_with(root)).unwrap_or(false)
}

/// Canonicalize the longest existing prefix of `path`, normalizing symlinks and `..` in it, so a
/// path whose final components do not exist yet still resolves to a real location.
fn canonical_existing_ancestor(path: &Path) -> Option<PathBuf> {
    let mut current = Some(path);
    while let Some(ancestor) = current {
        if let Ok(canonical) = std::fs::canonicalize(ancestor) {
            return Some(canonical);
        }
        current = ancestor.parent();
    }
    None
}

/// The durable `ai_workspace/` records (ADRs, registry, briefs) always shown to the agents.
const WORKSPACE_RECORDS: &[&str] = &["ai_workspace/adr", "ai_workspace/registry", "ai_workspace/briefs"];

/// The durable workspace record dirs as owned path strings, for `diff_of`.
fn record_paths() -> Vec<String> {
    WORKSPACE_RECORDS.iter().map(|record| record.to_string()).collect()
}

/// The paths the `verify run` agent diff covers: the touched files plus the durable record dirs.
fn diff_paths(touched: &[String]) -> Vec<String> {
    let mut paths = touched.to_vec();
    paths.extend(record_paths());
    paths
}

/// Whether `swe-harness check --changed` passes clean, proving the mechanical rules.
fn deterministic_check_clean() -> Result<bool> {
    let exe = std::env::current_exe().context("locating the swe-harness binary")?;
    let output = Command::new(exe).args(["check", "--changed"]).output().context("running check --changed")?;
    Ok(output.status.success())
}

/// The change size (files changed, lines added+deleted) from `git diff --numstat` over the set.
fn change_size(changed: &[String]) -> Result<(usize, usize)> {
    let mut args = vec!["diff".to_string(), "HEAD".to_string(), "--numstat".to_string(), "--".to_string()];
    args.extend(changed.iter().cloned());
    let output = Command::new("git").args(&args).output().context("running git diff --numstat")?;
    Ok(count_numstat(&String::from_utf8_lossy(&output.stdout)))
}

/// Count files and added+deleted lines from `git diff --numstat` output.
fn count_numstat(text: &str) -> (usize, usize) {
    let (mut files, mut lines) = (0usize, 0usize);
    for line in text.lines() {
        // numstat columns: "<added>\t<deleted>\t<path>"; a binary file reports "-" for a count.
        let mut columns = line.split('\t');
        let added = columns.next().and_then(|count| count.parse::<usize>().ok()).unwrap_or(0);
        let deleted = columns.next().and_then(|count| count.parse::<usize>().ok()).unwrap_or(0);
        files += 1;
        lines += added + deleted;
    }
    (files, lines)
}

/// Group the dimensions into agent clusters by change size: one combined agent for a small change,
/// one agent per dimension for a large one, and about `concurrency` clusters in between.
fn cluster_dimensions<'a>(dims: &[&'a Dimension], files: usize, lines: usize, config: &HarnessConfig) -> Vec<Vec<&'a Dimension>> {
    let verify = &config.verify;
    if dims.is_empty() {
        return Vec::new();
    }
    // Small: a single agent judges every dimension.
    if files <= verify.small_change_files && lines <= verify.small_change_lines {
        return vec![dims.to_vec()];
    }
    // Large (or a new subsystem): one agent per dimension.
    if files > verify.large_change_files || lines > verify.large_change_lines {
        return dims.iter().map(|dim| vec![*dim]).collect();
    }
    // Medium: about `concurrency` clusters.
    let groups = verify.concurrency.max(1).min(dims.len());
    let per = dims.len().div_ceil(groups);
    dims.chunks(per).map(<[&Dimension]>::to_vec).collect()
}

/// Judge each cluster with one sandboxed agent, capped at the concurrency and agent budget, in
/// waves. Any agent error fails the whole run.
fn run_clusters(clusters: &[Vec<&Dimension>], diff: &str, config: &HarnessConfig, sandbox: &Path) -> Result<Vec<PrincipleVerdict>> {
    let concurrency = config.verify.concurrency.max(1);
    // The repo root to read on-disk context (concepts.toml, the ADR list) from for the agents.
    let repo = config.repo_root();
    // Respect the hard agent cap on the number of clusters.
    let capped = &clusters[..clusters.len().min(config.verify.max_agents)];
    let mut verdicts = Vec::new();
    for wave in capped.chunks(concurrency) {
        let (sender, receiver) = mpsc::channel();
        // A scoped thread per agent in this wave; the scope joins them before the loop continues.
        std::thread::scope(|scope| {
            for cluster in wave {
                let sender = sender.clone();
                let model = cluster_model(cluster, config).to_string();
                scope.spawn(move || {
                    let _ = sender.send(judge_cluster(cluster, &model, diff, sandbox, repo));
                });
            }
        });
        // Drop the original sender so the receiver iterator ends once the clones are gone.
        drop(sender);
        for received in receiver {
            verdicts.extend(received?);
        }
    }
    Ok(verdicts)
}

/// The strongest model among a cluster's dimensions, so a cluster is judged by the model its
/// hardest dimension warrants.
fn cluster_model<'a>(cluster: &[&'a Dimension], config: &'a HarnessConfig) -> &'a str {
    cluster
        .iter()
        .map(|dim| dim.effective_model(&config.verify.models))
        .max_by_key(|model| model_rank(model))
        .unwrap_or("haiku")
}

/// Rank models so the strongest can be chosen for a cluster: opus > sonnet > anything else.
fn model_rank(model: &str) -> u8 {
    if model.contains("opus") {
        3
    } else if model.contains("sonnet") {
        2
    } else {
        1
    }
}

/// Judge one cluster of dimensions with a single sandboxed agent, requiring a verdict for each.
fn judge_cluster(dims: &[&Dimension], model: &str, diff: &str, sandbox: &Path, repo: &Path) -> Result<Vec<PrincipleVerdict>> {
    let stdout = agent::run_claude(&agent::build_prompt(dims, diff, repo), model, sandbox)?;
    let verdicts = agent::parse_verdicts(&stdout)?;
    // A strict gate seals nothing partial: every requested dimension must come back judged.
    for dim in dims {
        if !verdicts.iter().any(|verdict| verdict.id == dim.id) {
            bail!("no verdict returned for dimension {}", dim.id);
        }
    }
    Ok(verdicts)
}

#[cfg(test)]
mod tests {
    use super::super::{git_in, init_test_repo};
    use super::*;

    /// Small changes cluster into one agent; large ones fan out to one agent per dimension.
    #[test]
    fn cluster_dimensions_sizes_the_fanout() {
        let make = |id: &str| Dimension {
            id: id.to_string(),
            model: "haiku".to_string(),
            may_block: false,
            deterministically_confirmed: false,
            rubric: String::new(),
        };
        let owned = [make("a"), make("b"), make("c")];
        let dims: Vec<&Dimension> = owned.iter().collect();
        let config = HarnessConfig::default();
        // Small (1 file, 10 lines): a single combined agent.
        assert_eq!(cluster_dimensions(&dims, 1, 10, &config).len(), 1);
        // Large (20 files): one agent per dimension.
        assert_eq!(cluster_dimensions(&dims, 20, 9000, &config).len(), 3);
    }

    /// The agent diff always covers the durable workspace records alongside the touched files.
    #[test]
    fn diff_paths_includes_workspace_records() {
        let paths = diff_paths(&["src/a.rs".to_string()]);
        assert!(paths.contains(&"src/a.rs".to_string()));
        assert!(paths.iter().any(|path| path == "ai_workspace/adr"));
        assert!(paths.iter().any(|path| path == "ai_workspace/registry"));
        assert!(paths.iter().any(|path| path == "ai_workspace/briefs"));
    }

    /// numstat output sums files and lines; a binary file counts one file and no lines.
    #[test]
    fn count_numstat_sums_files_and_lines() {
        assert_eq!(count_numstat("3\t2\tsrc/a.rs\n10\t0\tsrc/b.rs\n"), (2, 15));
        assert_eq!(count_numstat("-\t-\tbin.png\n"), (1, 0));
        assert_eq!(count_numstat(""), (0, 0));
    }

    /// An empty lane (a branch at HEAD) is sealed pass without the swarm, so the merge gate admits it.
    #[test]
    fn lane_seals_pass_for_an_empty_lane() {
        let repo = std::env::temp_dir().join(format!("swe-harness-lane-{}", std::process::id()));
        init_test_repo(&repo);
        // A branch at HEAD brings no new commits, so the lane diff is empty.
        git_in(&repo, &["branch", "lane"]);
        let mut config = HarnessConfig::default();
        config.base_dir = repo.clone();
        let workspace = repo.join("ai_workspace");
        assert!(lane(workspace.to_str().unwrap(), &config, "lane", None).expect("lane"));
        // Exactly one passing lane record was sealed, keyed to the tip.
        let lanes = repo.join("ai_workspace/verification/lanes");
        assert_eq!(std::fs::read_dir(&lanes).map(Iterator::count).unwrap_or(0), 1);
        let _ = std::fs::remove_dir_all(&repo);
    }

    /// A non-empty lane is judged (via an injected stub) and sealed to its verdict.
    #[test]
    fn lane_judges_and_seals_a_nonempty_lane() {
        let repo = std::env::temp_dir().join(format!("swe-harness-lanefull-{}", std::process::id()));
        init_test_repo(&repo);
        // A lane with a commit the base does not have, so the diff is non-empty.
        git_in(&repo, &["checkout", "-q", "-b", "lane"]);
        std::fs::write(repo.join("a.rs"), "fn a() {}").expect("write");
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-qm", "work"]);
        git_in(&repo, &["checkout", "-q", "-"]);
        let mut config = HarnessConfig::default();
        config.base_dir = repo.clone();
        let workspace = repo.join("ai_workspace");
        let workspace = workspace.to_str().unwrap();
        // A stub judge that fails one dimension: the lane seals a fail and reports not-ok.
        let stub = |_: &str, _: usize, _: usize, _: &HarnessConfig, _: bool| {
            Ok(vec![PrincipleVerdict { id: "x".to_string(), verdict: Verdict::Fail, evidence: "stub".to_string() }])
        };
        assert!(!lane_with(workspace, &config, "lane", stub).expect("lane"));
        // A lane record was sealed for the tip.
        let lanes = repo.join("ai_workspace/verification/lanes");
        assert_eq!(std::fs::read_dir(&lanes).map(Iterator::count).unwrap_or(0), 1);
        let _ = std::fs::remove_dir_all(&repo);
    }

    /// The diff path list keeps in-repo paths (relative and absolute) and drops ones outside it,
    /// so a touched file beyond the work tree (an auto-memory note) never aborts `git diff`.
    #[test]
    fn paths_in_work_tree_drops_outside_paths() {
        let repo = std::env::temp_dir().join(format!("swe-harness-intree-{}", std::process::id()));
        init_test_repo(&repo);
        let inside = repo.join("inside.rs");
        std::fs::write(&inside, "fn a() {}").expect("write inside");
        let outside = std::env::temp_dir().join(format!("swe-harness-outside-{}.md", std::process::id()));
        std::fs::write(&outside, "note").expect("write outside");
        let paths = vec![
            "ai_workspace/adr".to_string(),
            inside.to_string_lossy().to_string(),
            outside.to_string_lossy().to_string(),
        ];
        let kept = paths_in_work_tree(&paths, &repo);
        assert!(kept.iter().any(|path| path.contains("ai_workspace/adr")), "relative path kept");
        assert!(kept.iter().any(|path| path.contains("inside.rs")), "in-repo absolute path kept");
        assert!(!kept.iter().any(|path| path.contains("outside")), "out-of-repo path dropped");
        // A `..` escape is dropped; a not-yet-existing in-repo path is kept (its ancestor resolves).
        assert!(paths_in_work_tree(&["../escape.rs".to_string()], &repo).is_empty(), "../ escape dropped");
        assert!(
            paths_in_work_tree(&["ai_workspace/new.md".to_string()], &repo).contains(&"ai_workspace/new.md".to_string()),
            "a new in-repo path is kept"
        );
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_file(&outside);
    }

    /// Running verify lane from inside the lane's own worktree is refused, not sealed as empty.
    #[test]
    fn lane_refuses_from_inside_the_lane_worktree() {
        let repo = std::env::temp_dir().join(format!("swe-harness-onlane-{}", std::process::id()));
        init_test_repo(&repo);
        git_in(&repo, &["checkout", "-q", "-b", "lane"]);
        let mut config = HarnessConfig::default();
        config.base_dir = repo.clone();
        let workspace = repo.join("ai_workspace");
        let stub = |_: &str, _: usize, _: usize, _: &HarnessConfig, _: bool| Ok(Vec::new());
        assert!(lane_with(workspace.to_str().unwrap(), &config, "lane", stub).is_err());
        let _ = std::fs::remove_dir_all(&repo);
    }
}
