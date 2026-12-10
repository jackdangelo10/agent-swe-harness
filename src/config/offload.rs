//! Offload settings: the external executors `swe-harness offload` may route mechanical work to.
//!
//! Parses the `[offload]` block of `harness.config.toml`. Executors are listed cheapest first
//! and tried in that order; a tool whose model names change can have them resolved from its own
//! model listing. Every field has a default, so the block may be omitted; listing any
//! `[[offload.executor]]` replaces the built-in ladder (ollama, antigravity, codex) entirely.

use std::collections::BTreeMap;

use clap::ValueEnum;
use serde::Deserialize;

/// The session-only settings that let Antigravity edit headlessly: workspace access only, and an
/// allowlist of file-management and read-only commands. Without it, headless mode denies every
/// command and the task ends with no output. Git commands that write are deliberately absent.
const AGY_EDIT_SETTINGS: &str = r#"{"allowNonWorkspaceAccess":false,"permissions":{"allow":["command(mv)","command(mkdir)","command(rmdir)","command(find)","command(ls)","command(rg)","command(grep)","command(cat)","command(head)","command(tail)","command(wc)","command(sed)","command(git status)","command(git diff)","command(git ls-files)","command(git grep)"]}}"#;

/// The placeholder an executor command uses for the task prompt; without it the prompt is piped on stdin.
pub const PROMPT_SLOT: &str = "{prompt}";
/// The placeholder an executor command uses for the model configured at the requested level.
pub const MODEL_SLOT: &str = "{model}";

/// How much capability a task needs; selects the executor's model for that level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Rote work: the cheapest model the executor offers.
    Low,
    /// Work with some reading or several steps.
    Medium,
    /// The executor's strongest model, for the largest mechanical tasks.
    High,
}

impl Level {
    /// The lowercase name used in config keys and messages.
    pub fn label(self) -> &'static str {
        match self {
            Level::Low => "low",
            Level::Medium => "medium",
            Level::High => "high",
        }
    }
}

/// Settings for `swe-harness offload`.
#[derive(Debug, Deserialize)]
pub struct OffloadConfig {
    /// Whether tasks may be routed to executors at all.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Longest an executor or an `offload exec` command may run before it is killed.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// Largest prompt (instruction plus inputs) sent to an executor; larger is refused, never truncated.
    #[serde(default = "default_max_input")]
    pub max_input_bytes: usize,
    /// How many trailing log lines `offload exec` prints.
    #[serde(default = "default_tail")]
    pub tail_lines: usize,
    /// The executors, cheapest first.
    #[serde(default = "default_executors")]
    pub executor: Vec<Executor>,
}

/// One external tool the router can run headlessly.
#[derive(Debug, Clone, Deserialize)]
pub struct Executor {
    /// The name shown in status and result lines.
    pub name: String,
    /// The command for text-only tasks, run in an empty directory; empty means unsupported.
    #[serde(default)]
    pub text: Vec<String>,
    /// The command for tasks that edit the repository, run at its root; empty means unsupported.
    #[serde(default)]
    pub edit: Vec<String>,
    /// An optional command that must exit zero for the executor to count as available.
    #[serde(default)]
    pub probe: Vec<String>,
    /// An optional command that lists the tool's current model ids, one per line (first field).
    /// When set, a level's model may be a `*` pattern resolved against that list at run time.
    #[serde(default)]
    pub models: Vec<String>,
    /// The command the user runs to sign in, shown when the probe fails.
    #[serde(default)]
    pub login: String,
    /// The model substituted for the model placeholder at each level.
    #[serde(default)]
    pub levels: BTreeMap<Level, String>,
}

impl Default for OffloadConfig {
    /// The defaults that match the commented `[offload]` block in `harness.config.toml`.
    fn default() -> Self {
        Self {
            enabled: default_true(),
            timeout_secs: default_timeout(),
            max_input_bytes: default_max_input(),
            tail_lines: default_tail(),
            executor: default_executors(),
        }
    }
}

/// Serde default for an enabled flag.
fn default_true() -> bool {
    true
}

/// Ten minutes: long enough for a test suite, short enough to notice a hung tool.
fn default_timeout() -> u64 {
    600
}

/// A prompt cap well under the operating system's argument-size limit.
fn default_max_input() -> usize {
    200_000
}

/// Enough trailing lines to show a test summary without flooding the caller.
fn default_tail() -> usize {
    40
}

/// Build an owned argument list from literals.
fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_string()).collect()
}

/// The built-in ladder, cheapest first, with commands verified against the installed tools.
fn default_executors() -> Vec<Executor> {
    // Ollama is local text generation; it stays unavailable until a pulled model is configured.
    let ollama = Executor {
        name: "ollama".into(),
        text: argv(&["ollama", "run", MODEL_SLOT, "--hidethinking"]),
        edit: Vec::new(),
        probe: argv(&["ollama", "show", MODEL_SLOT]),
        models: Vec::new(),
        login: String::new(),
        levels: BTreeMap::new(),
    };
    // Antigravity does not read stdin. Its model names change with each release, so the levels
    // are patterns resolved against the live `agy models` list. Its probe and codex's exit
    // non-zero when signed out.
    let antigravity = Executor {
        name: "antigravity".into(),
        text: argv(&["agy", "-p", PROMPT_SLOT, "--mode", "plan", "--model", MODEL_SLOT]),
        edit: argv(&["agy", "-p", PROMPT_SLOT, "--mode", "accept-edits", "--model", MODEL_SLOT, "--settings", AGY_EDIT_SETTINGS]),
        probe: argv(&["agy", "usage"]),
        models: argv(&["agy", "models"]),
        login: "agy".into(),
        levels: BTreeMap::from([
            (Level::Low, "*-low".to_string()),
            (Level::Medium, "*-medium".to_string()),
            (Level::High, "*-high".to_string()),
        ]),
    };
    // Codex reads the prompt on stdin and enforces its own read-only or workspace-write sandbox.
    let codex = Executor {
        name: "codex".into(),
        text: argv(&["codex", "exec", "--sandbox", "read-only", "--skip-git-repo-check", "--ephemeral", "-"]),
        edit: argv(&["codex", "exec", "--sandbox", "workspace-write", "--ephemeral", "-"]),
        probe: argv(&["codex", "login", "status"]),
        models: Vec::new(),
        login: "codex login".into(),
        levels: BTreeMap::new(),
    };
    vec![ollama, antigravity, codex]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_block_yields_the_built_in_ladder() {
        let config = OffloadConfig::default();
        let names: Vec<&str> = config.executor.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["ollama", "antigravity", "codex"]);
        assert!(config.enabled);
    }

    #[test]
    fn listed_executors_replace_the_ladder_and_levels_parse() {
        let text = "timeout_secs = 5\n[[executor]]\nname = \"local\"\ntext = [\"ollama\", \"run\", \"{model}\"]\n[executor.levels]\nlow = \"gemma4\"\n";
        let config: OffloadConfig = toml::from_str(text).expect("parse offload block");
        assert_eq!(config.timeout_secs, 5);
        assert_eq!(config.executor.len(), 1);
        assert_eq!(config.executor[0].levels.get(&Level::Low).map(String::as_str), Some("gemma4"));
        assert!(config.executor[0].edit.is_empty());
    }
}
