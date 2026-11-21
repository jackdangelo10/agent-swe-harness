//! Spawning a headless verification agent and reading its verdict.
//!
//! Each agent is a `claude -p` process run in an isolated empty sandbox directory, so it has no
//! repository and no `.claude` hooks to reach: it judges only the diff carried in its prompt and
//! cannot edit the repo, clear the ledger, or recursively trip the gate. This module owns the
//! sandbox, the prompt, the process, and the parsing of the JSON envelope it prints.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use super::dimensions::Dimension;
use super::PrincipleVerdict;

/// The JSON schema the agent's structured output is validated against, so the verdicts arrive in a
/// known shape rather than as free text to be salvaged. `--json-schema` requires an object at the
/// top level, hence the `verdicts` wrapper.
const VERDICT_SCHEMA: &str = r#"{"type":"object","properties":{"verdicts":{"type":"array","items":{"type":"object","properties":{"id":{"type":"string"},"verdict":{"type":"string","enum":["pass","fail","blocked"]},"evidence":{"type":"string"}},"required":["id","verdict","evidence"]}}},"required":["verdicts"]}"#;

/// An isolated, empty working directory for the spawned agents, removed on drop.
///
/// Running each agent here, rather than in the repo, is what keeps a verification agent from
/// reaching the repository or the harness hooks: there is nothing here to edit or trip.
pub struct Sandbox {
    /// The temp directory the agents run in.
    dir: PathBuf,
}

impl Sandbox {
    /// Create a fresh, empty sandbox directory under the system temp dir.
    pub fn create() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("swe-harness-verify-{}", std::process::id()));
        // Start from a clean directory even if a prior run left one behind.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).with_context(|| format!("creating sandbox {}", dir.display()))?;
        Ok(Self { dir })
    }

    /// The sandbox path to run agents in.
    pub fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for Sandbox {
    /// Remove the sandbox directory; a failure here is not worth surfacing.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Run `claude -p` in the sandbox with the prompt on stdin (so a large diff never overflows the
/// argument limit) and return its stdout. The sandbox working directory keeps the agent away from
/// the repository and the harness hooks.
pub fn run_claude(prompt: &str, model: &str, sandbox: &Path) -> Result<String> {
    let mut child = Command::new("claude")
        .args(["-p", "--output-format", "json", "--model", model, "--json-schema", VERDICT_SCHEMA])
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
pub fn build_prompt(dims: &[&Dimension], diff: &str) -> String {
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
         only.\n\nDimensions:\n{rubrics}\nReturn ONLY a JSON object with a `verdicts` array, one \
         entry per dimension, no prose and no markdown fences:\n{{\"verdicts\": [{{\"id\": \
         \"<dimension>\", \"verdict\": {options}, \"evidence\": \"1-2 sentences citing \
         file:line\"}}]}}\n\nUse \"fail\" only for a concrete, fixable violation you can \
         cite.\n\nDiff:\n{diff}\n",
        rubrics = rubrics,
        options = options,
        diff = diff,
    )
}

/// The outer JSON envelope that `claude -p --output-format json` prints.
#[derive(Deserialize)]
struct ClaudeOutput {
    /// The model's textual result: the schema-validated verdict JSON, as a string.
    result: String,
    /// Whether Claude itself reported an error.
    #[serde(default)]
    is_error: bool,
}

/// The schema-validated structured result: the `verdicts` wrapper the `--json-schema` enforces.
#[derive(Deserialize)]
struct Verdicts {
    /// One verdict per judged dimension.
    verdicts: Vec<PrincipleVerdict>,
}

/// Parse the per-dimension verdicts from a `claude -p` JSON envelope.
///
/// The `--json-schema` constrains the agent's output to the typed `{ "verdicts": [...] }` shape, so
/// the inner result deserializes straight into `Verdicts` rather than being salvaged from free text.
pub fn parse_verdicts(stdout: &str) -> Result<Vec<PrincipleVerdict>> {
    let outer: ClaudeOutput = serde_json::from_str(stdout.trim()).context("parsing the claude envelope")?;
    if outer.is_error {
        bail!("claude reported an error");
    }
    let inner = extract_json(outer.result.trim());
    let parsed: Verdicts = serde_json::from_str(&inner).with_context(|| format!("parsing the verdict schema from: {inner}"))?;
    Ok(parsed.verdicts)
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
    use super::super::Verdict;

    /// Fences and surrounding prose are stripped down to the JSON payload.
    #[test]
    fn extract_json_strips_fences_and_prose() {
        assert_eq!(extract_json("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(extract_json("here it is: {\"a\":1} done"), "{\"a\":1}");
        assert_eq!(extract_json("[{\"a\":1}]"), "[{\"a\":1}]");
    }

    /// Verdicts deserialize from the schema-validated `{ "verdicts": [...] }` result.
    #[test]
    fn parse_verdicts_reads_the_schema() {
        let out = r#"{"result":"{\"verdicts\":[{\"id\":\"typing\",\"verdict\":\"fail\",\"evidence\":\"x\"},{\"id\":\"intent\",\"verdict\":\"pass\",\"evidence\":\"ok\"}]}","is_error":false}"#;
        let verdicts = parse_verdicts(out).expect("verdicts");
        assert_eq!(verdicts.len(), 2);
        assert_eq!(verdicts[0].verdict, Verdict::Fail);
    }

    /// An error envelope, or output that is not the verdict schema, is an error, not a false pass.
    #[test]
    fn parse_verdicts_rejects_error_and_malformed() {
        assert!(parse_verdicts(r#"{"result":"","is_error":true}"#).is_err());
        assert!(parse_verdicts(r#"{"result":"no json here","is_error":false}"#).is_err());
    }
}
