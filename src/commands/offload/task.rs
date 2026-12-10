//! `offload task`: hand a mechanical task to the cheapest executor that can do it.
//!
//! Walks the configured executors in order, skipping the unavailable, and accepts the first
//! whose output passes the task's success test. Text tasks run in an empty sandbox; edit tasks
//! run in the repository, where the refs must not move and a failed executor that changed files
//! ends the walk. When nothing succeeds the caller is told to do the task itself.

use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Context, Result};

use super::executor::{invoke, resolve, Mode};
use super::process::NESTED_ENV;
use super::repo_state::RepoState;
use crate::cli::{OffloadTaskArgs, TaskKind};
use crate::commands::verify::Sandbox;
use crate::config::{Executor, HarnessConfig};

/// The line an executor replies with when it cannot do the task exactly.
const CANNOT_PREFIX: &str = "CANNOT:";
/// The final line an edit executor must end with to claim completion.
const DONE_LINE: &str = "DONE";

/// The shared instructions for a text task.
const TEXT_RULES: &str = "You are completing a mechanical writing task. Use only the instruction and inputs below. Do not ask questions and do not use tools. Reply with the finished text only, with no preamble. If the task cannot be done from what is given, reply with a single line: CANNOT: <reason>.";
/// The shared instructions for a task that edits the repository.
const EDIT_RULES: &str = "You are completing a mechanical change in this repository. Do exactly what the instruction says and nothing else. Do not change behavior, do not reformat unrelated code, and do not commit, stage, push, switch branches, or otherwise alter git history. If the instruction is ambiguous or cannot be done exactly, change nothing and reply with a single line: CANNOT: <reason>. When finished, list the files you changed and end with a final line that is exactly DONE.";

impl TaskKind {
    /// Whether this kind only produces text or edits the repository.
    fn mode(self) -> Mode {
        match self {
            TaskKind::Draft | TaskKind::Digest => Mode::Text,
            TaskKind::Move | TaskKind::Replace => Mode::Edit,
        }
    }

    /// The kind-specific sentence added to the shared rules.
    fn guidance(self) -> &'static str {
        match self {
            TaskKind::Draft => "Write exactly the text requested, in the requested format.",
            TaskKind::Digest => "Summarize the supplied material for an engineer: the outcome first, then each failure or anomaly with the line that identifies it. Quote error text exactly and invent nothing.",
            TaskKind::Move => "Move or rename the named files and update every reference to the moved paths, including imports, includes, configuration, and documentation.",
            TaskKind::Replace => "Apply the stated replacement everywhere it applies, exactly as written.",
        }
    }

    /// The lowercase name used in messages.
    fn label(self) -> &'static str {
        match self {
            TaskKind::Draft => "draft",
            TaskKind::Digest => "digest",
            TaskKind::Move => "move",
            TaskKind::Replace => "replace",
        }
    }
}

/// An executor that can take the task, with the model resolved for the requested level.
struct Candidate<'a> {
    /// The executor to run.
    executor: &'a Executor,
    /// The model to substitute into its command; empty when the command names none.
    model: String,
}

impl Candidate<'_> {
    /// The executor's name, with its model when one was resolved.
    fn describe(&self) -> String {
        if self.model.is_empty() {
            self.executor.name.clone()
        } else {
            format!("{} ({})", self.executor.name, self.model)
        }
    }
}

/// Route one task; returns whether an executor completed it.
pub fn run(config: &HarnessConfig, args: &OffloadTaskArgs) -> Result<bool> {
    if !config.offload.enabled {
        eprintln!("offload: disabled in [offload]; do this task directly");
        return Ok(false);
    }
    // An executor that reads the repo's rules must not hand its own task to another executor.
    if std::env::var_os(NESTED_ENV).is_some() {
        eprintln!("offload: already inside an offloaded task; do this task directly");
        return Ok(false);
    }
    let mode = args.kind.mode();
    let prompt = build_prompt(args.kind, &args.instruction, &args.input, config.offload.max_input_bytes)?;
    // Keep only the executors that can take this mode and level, saying why the rest cannot.
    let mut ready: Vec<Candidate> = Vec::new();
    for executor in &config.offload.executor {
        match resolve(executor, mode, args.level) {
            Ok(model) => ready.push(Candidate { executor, model }),
            Err(reason) => eprintln!("offload: skip {} ({reason})", executor.name),
        }
    }
    if args.dry_run {
        match ready.first() {
            Some(candidate) => println!("offload: {} would run on {}", args.kind.label(), candidate.describe()),
            None => println!("offload: no executor available for {}; do this task directly", args.kind.label()),
        }
        return Ok(!ready.is_empty());
    }
    let timeout = Duration::from_secs(config.offload.timeout_secs);
    let done = match mode {
        Mode::Text => run_text(&ready, args, &prompt, timeout)?,
        Mode::Edit => run_edit(&ready, args, &prompt, timeout, config.repo_root())?,
    };
    if !done {
        eprintln!("offload: not offloaded; do this {} task directly", args.kind.label());
    }
    Ok(done)
}

/// Assemble the prompt from the rules, the instruction, and the input files.
///
/// Errors when the instruction is empty or the prompt exceeds `max_bytes`; inputs are never truncated.
fn build_prompt(kind: TaskKind, instruction: &str, inputs: &[std::path::PathBuf], max_bytes: usize) -> Result<String> {
    if instruction.trim().is_empty() {
        bail!("offload task needs a non-empty instruction");
    }
    let rules = match kind.mode() {
        Mode::Text => TEXT_RULES,
        Mode::Edit => EDIT_RULES,
    };
    let mut prompt = format!("{rules} {}\n\nInstruction:\n{}\n", kind.guidance(), instruction.trim());
    for path in inputs {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading input {}", path.display()))?;
        prompt.push_str(&format!("\n--- input: {} ---\n{text}\n", path.display()));
    }
    if prompt.len() > max_bytes {
        bail!("the prompt is {} bytes, over the {max_bytes}-byte [offload] max_input_bytes limit; narrow the inputs", prompt.len());
    }
    Ok(prompt)
}

/// Whether an executor's output counts as a completed task of this mode, or why not.
fn accept(mode: Mode, output: &str) -> Result<(), String> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return Err("produced no output".to_string());
    }
    if let Some(line) = trimmed.lines().find(|line| line.trim_start().starts_with(CANNOT_PREFIX)) {
        return Err(line.trim().to_string());
    }
    // An edit must claim completion explicitly; a bare exit status proves nothing.
    if mode == Mode::Edit && trimmed.lines().last().map(str::trim) != Some(DONE_LINE) {
        return Err(format!("did not end with {DONE_LINE}"));
    }
    Ok(())
}

/// Run one executor and judge its output; `Err` carries why the attempt does not count.
fn attempt(candidate: &Candidate, mode: Mode, prompt: &str, cwd: &Path, timeout: Duration) -> Result<String, String> {
    let output = invoke(candidate.executor, mode, &candidate.model, prompt, cwd, timeout).map_err(|error| format!("{error:#}"))?;
    accept(mode, &output).map(|()| output)
}

/// Try each ready executor on a text task in an empty sandbox; print the first accepted text.
fn run_text(ready: &[Candidate], args: &OffloadTaskArgs, prompt: &str, timeout: Duration) -> Result<bool> {
    let sandbox = Sandbox::create()?;
    for candidate in ready {
        match attempt(candidate, Mode::Text, prompt, sandbox.path(), timeout) {
            Ok(output) => {
                // The text alone goes to stdout so the caller can redirect it to a file.
                eprintln!("offload: {} done by {}", args.kind.label(), candidate.describe());
                println!("{}", output.trim());
                return Ok(true);
            }
            Err(reason) => eprintln!("offload: {} failed ({reason})", candidate.describe()),
        }
    }
    Ok(false)
}

/// Try each ready executor on an edit task in `repo`, guarding the refs and a half-changed tree.
fn run_edit(ready: &[Candidate], args: &OffloadTaskArgs, prompt: &str, timeout: Duration, repo: &Path) -> Result<bool> {
    let before = RepoState::capture(repo)?;
    for candidate in ready {
        let result = attempt(candidate, Mode::Edit, prompt, repo, timeout);
        let after = RepoState::capture(repo)?;
        // Moving a ref is never part of a mechanical edit and would sidestep the commit guards.
        if before.refs_moved(&after) {
            bail!("{} changed git refs or HEAD, which an offloaded edit must never do; inspect the repository before continuing", candidate.describe());
        }
        let changed = before.new_entries(&after).join("\n");
        match result {
            Ok(output) => {
                println!("offload: {} done by {}\nchanged:\n{changed}\n---\n{}", args.kind.label(), candidate.describe(), output.trim());
                return Ok(true);
            }
            Err(reason) if before.tree_changed(&after) => {
                // Another executor must not start from a half-changed tree.
                eprintln!("offload: {} failed ({reason}) after changing the working tree; review these and finish directly:\n{changed}", candidate.describe());
                return Ok(false);
            }
            Err(reason) => eprintln!("offload: {} failed ({reason})", candidate.describe()),
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
