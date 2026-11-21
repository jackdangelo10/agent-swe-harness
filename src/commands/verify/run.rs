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

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::config::HarnessConfig;

use super::dimensions::{self, Dimension};
use super::{changed_files, seal_attested, touched_files, PrincipleVerdict, Verdict};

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
    let diff = git_diff(&touched_files(workspace))?;
    let (files, lines) = change_size(&changed)?;
    // Load the dimensions and split off the ones the deterministic checker already proves, which
    // are auto-passed when `check --changed` is clean.
    let dims = dimensions::load(Path::new(DIMENSIONS_PATH))?;
    let check_clean = config.verify.skip_deterministically_confirmed && deterministic_check_clean()?;
    let (confirmed, to_judge): (Vec<&Dimension>, Vec<&Dimension>) =
        dims.iter().partition(|dim| check_clean && dim.deterministically_confirmed);
    // Cluster the dimensions by change size and judge each cluster with a sandboxed agent.
    let clusters = cluster_dimensions(&to_judge, files, lines, config);
    let sandbox = Sandbox::create()?;
    let mut verdicts = run_clusters(&clusters, &diff, config, sandbox.path())?;
    // Record an auto-pass for every dimension the mechanical check already proved.
    for dim in confirmed {
        verdicts.push(PrincipleVerdict {
            id: dim.id.clone(),
            verdict: Verdict::Pass,
            evidence: "deterministic check passed clean".to_string(),
        });
    }
    // Seal the attested record and report the outcome.
    let verdict = seal_attested(workspace, &verdicts)?;
    println!("verify run: sealed {} across {} dimensions", verdict.label(), verdicts.len());
    report_non_passing(&verdicts);
    Ok(verdict == Verdict::Pass)
}

/// An isolated, empty working directory for the spawned agents, removed on drop.
///
/// Running each agent here, rather than in the repo, is what keeps a verification agent from
/// reaching the repository or the harness hooks: there is nothing here to edit or trip.
struct Sandbox {
    /// The temp directory the agents run in.
    dir: PathBuf,
}

impl Sandbox {
    /// Create a fresh, empty sandbox directory under the system temp dir.
    fn create() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("swe-harness-verify-{}", std::process::id()));
        // Start from a clean directory even if a prior run left one behind.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).with_context(|| format!("creating sandbox {}", dir.display()))?;
        Ok(Self { dir })
    }

    /// The sandbox path to run agents in.
    fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for Sandbox {
    /// Remove the sandbox directory; a failure here is not worth surfacing.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Print each non-passing verdict so the agent or user sees what to fix.
fn report_non_passing(verdicts: &[PrincipleVerdict]) {
    for verdict in verdicts.iter().filter(|verdict| verdict.verdict != Verdict::Pass) {
        println!("  {} [{}] {}", verdict.verdict.label(), verdict.id, verdict.evidence);
    }
}

/// The diff of the touched files against HEAD, for the agents to judge.
///
/// A short intent-to-add (reversed immediately) makes untracked new files appear in the diff as
/// additions, so a brand-new file - like this very orchestrator - is judged rather than invisible.
fn git_diff(touched: &[String]) -> Result<String> {
    if touched.is_empty() {
        return Ok(String::new());
    }
    // Mark the files intent-to-add so new ones show up, diff, then undo the intent-to-add. For an
    // already-tracked file both steps are no-ops, so the index is left exactly as it was.
    let _ = Command::new("git").args(["add", "--intent-to-add", "--"]).args(touched).output();
    let diff = Command::new("git").args(["diff", "HEAD", "--"]).args(touched).output().context("running git diff");
    let _ = Command::new("git").args(["reset", "--quiet", "--"]).args(touched).output();
    Ok(String::from_utf8_lossy(&diff?.stdout).to_string())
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
    let text = String::from_utf8_lossy(&output.stdout);
    let (mut files, mut lines) = (0usize, 0usize);
    for line in text.lines() {
        // numstat columns: "<added>\t<deleted>\t<path>"; a binary file reports "-" for a count.
        let mut columns = line.split('\t');
        let added = columns.next().and_then(|count| count.parse::<usize>().ok()).unwrap_or(0);
        let deleted = columns.next().and_then(|count| count.parse::<usize>().ok()).unwrap_or(0);
        files += 1;
        lines += added + deleted;
    }
    Ok((files, lines))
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
                    let _ = sender.send(judge_cluster(cluster, &model, diff, sandbox));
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
fn judge_cluster(dims: &[&Dimension], model: &str, diff: &str, sandbox: &Path) -> Result<Vec<PrincipleVerdict>> {
    let stdout = run_claude(&build_prompt(dims, diff), model, sandbox)?;
    let verdicts = parse_verdicts(&stdout)?;
    // A strict gate seals nothing partial: every requested dimension must come back judged.
    for dim in dims {
        if !verdicts.iter().any(|verdict| verdict.id == dim.id) {
            bail!("no verdict returned for dimension {}", dim.id);
        }
    }
    Ok(verdicts)
}

/// Run `claude -p` in the sandbox with the prompt on stdin (so a large diff never overflows the
/// argument limit) and return its stdout. The sandbox working directory keeps the agent away from
/// the repository and the harness hooks.
fn run_claude(prompt: &str, model: &str, sandbox: &Path) -> Result<String> {
    let mut child = Command::new("claude")
        .args(["-p", "--output-format", "json", "--model", model])
        .current_dir(sandbox)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("spawning claude")?;
    // Write the prompt, then close stdin so the agent begins; claude reads it fully before replying.
    child
        .stdin
        .take()
        .context("claude stdin was not captured")?
        .write_all(prompt.as_bytes())
        .context("writing the prompt to claude")?;
    let output = child.wait_with_output().context("waiting on claude")?;
    if !output.status.success() {
        bail!("claude exited with status {}", output.status);
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Build the judging prompt for a cluster of one or more dimensions.
fn build_prompt(dims: &[&Dimension], diff: &str) -> String {
    let may_block = dims.iter().any(|dim| dim.may_block);
    let options = if may_block { "\"pass\" | \"fail\" | \"blocked\"" } else { "\"pass\" | \"fail\"" };
    // One labeled rubric per dimension the agent must judge.
    let mut rubrics = String::new();
    for dim in dims {
        rubrics.push_str(&format!("- {}: {}\n", dim.id, dim.rubric));
    }
    format!(
        "You are a verification agent judging engineering dimensions of a code change. You have no \
         tools; judge only from the diff below, strictly and concretely, and reply with JSON \
         only.\n\nDimensions:\n{rubrics}\nReturn ONLY a JSON array, one object per dimension, no \
         prose and no markdown fences:\n[{{\"id\": \"<dimension>\", \"verdict\": {options}, \
         \"evidence\": \"1-2 sentences citing file:line\"}}]\n\nUse \"fail\" only for a concrete, \
         fixable violation you can cite.\n\nDiff:\n{diff}\n",
        rubrics = rubrics,
        options = options,
        diff = diff,
    )
}

/// The outer JSON envelope that `claude -p --output-format json` prints.
#[derive(Deserialize)]
struct ClaudeOutput {
    /// The model's textual result: the verdict JSON, as a string.
    result: String,
    /// Whether Claude itself reported an error.
    #[serde(default)]
    is_error: bool,
}

/// Parse the per-dimension verdicts from a `claude -p` JSON envelope.
///
/// The agent is asked for a JSON array; a lone object (one dimension) is tolerated and wrapped.
fn parse_verdicts(stdout: &str) -> Result<Vec<PrincipleVerdict>> {
    let outer: ClaudeOutput = serde_json::from_str(stdout.trim()).context("parsing the claude envelope")?;
    if outer.is_error {
        bail!("claude reported an error");
    }
    let inner = extract_json(outer.result.trim());
    if let Ok(list) = serde_json::from_str::<Vec<PrincipleVerdict>>(&inner) {
        return Ok(list);
    }
    if let Ok(one) = serde_json::from_str::<PrincipleVerdict>(&inner) {
        return Ok(vec![one]);
    }
    bail!("could not parse verdicts from: {inner}")
}

/// Extract the JSON object or array from text that may carry markdown fences or stray prose.
fn extract_json(text: &str) -> String {
    let trimmed = text.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    // Narrow to the outermost braces or brackets so any leading or trailing prose is dropped.
    match (trimmed.find(['{', '[']), trimmed.rfind(['}', ']'])) {
        (Some(start), Some(end)) if end >= start => trimmed[start..=end].to_string(),
        _ => trimmed.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fences and surrounding prose are stripped down to the JSON payload.
    #[test]
    fn extract_json_strips_fences_and_prose() {
        assert_eq!(extract_json("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(extract_json("here it is: {\"a\":1} done"), "{\"a\":1}");
        assert_eq!(extract_json("[{\"a\":1}]"), "[{\"a\":1}]");
    }

    /// Verdicts parse from the envelope whether the model returns an array or a lone object.
    #[test]
    fn parse_verdicts_reads_array_and_object() {
        let array = r#"{"result":"[{\"id\":\"typing\",\"verdict\":\"fail\",\"evidence\":\"x\"},{\"id\":\"intent\",\"verdict\":\"pass\",\"evidence\":\"ok\"}]","is_error":false}"#;
        let verdicts = parse_verdicts(array).expect("array");
        assert_eq!(verdicts.len(), 2);
        assert_eq!(verdicts[0].verdict, Verdict::Fail);
        let object = r#"{"result":"{\"id\":\"typing\",\"verdict\":\"pass\",\"evidence\":\"ok\"}","is_error":false}"#;
        assert_eq!(parse_verdicts(object).expect("object").len(), 1);
    }

    /// An error envelope, or output with no verdict, is an error rather than a false pass.
    #[test]
    fn parse_verdicts_rejects_error_and_empty() {
        assert!(parse_verdicts(r#"{"result":"","is_error":true}"#).is_err());
        assert!(parse_verdicts(r#"{"result":"no json here","is_error":false}"#).is_err());
    }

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
}
