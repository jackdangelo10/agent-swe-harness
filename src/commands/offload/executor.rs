//! One external executor: whether it can take a task, and running it.
//!
//! An executor is a configured command template. Availability is decided without spending
//! quota (program on PATH, a model for the level, an optional probe), and a model pattern is
//! resolved against the tool's own live model listing; running it renders the
//! template and captures stdout. Judging whether the output is acceptable is the caller's job.

use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Result};

use super::process::{run_captured, tail};
use crate::config::{Executor, Level, MODEL_SLOT, PROMPT_SLOT};

/// How long an availability probe may run before the executor is treated as unavailable.
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
/// How many trailing stderr lines a failed executor contributes to the error.
const ERROR_TAIL_LINES: usize = 5;

/// Which of an executor's two commands a task needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Text in, text out, run in an empty directory.
    Text,
    /// Edits files in the repository.
    Edit,
}

impl Mode {
    /// The word used for this mode in messages and config.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Text => "text",
            Mode::Edit => "edit",
        }
    }

    /// The executor's command template for this mode.
    fn template(self, executor: &Executor) -> &[String] {
        match self {
            Mode::Text => &executor.text,
            Mode::Edit => &executor.edit,
        }
    }
}

/// The marker that makes a level's model a pattern to resolve against the executor's model list.
const PATTERN_MARK: char = '*';

/// Check that `executor` can take a task of this mode and level, and return the model to use
/// (empty when its command names none); the error says why it cannot.
pub fn resolve(executor: &Executor, mode: Mode, level: Level) -> Result<String, String> {
    let template = mode.template(executor);
    let Some(program) = template.first() else {
        return Err(format!("no {} command configured", mode.label()));
    };
    // A command that names the model slot needs a model for this level.
    let configured = executor.levels.get(&level).map(String::as_str).unwrap_or_default();
    let needs_model = template.iter().chain(&executor.probe).any(|part| part.contains(MODEL_SLOT));
    if needs_model && configured.is_empty() {
        return Err(format!("no model configured for level {}", level.label()));
    }
    if !on_path(program) {
        return Err(format!("`{program}` not found on PATH"));
    }
    // The probe confirms what PATH cannot: signed in, or a local model pulled.
    if let Some((probe, args)) = executor.probe.split_first() {
        let args: Vec<String> = args.iter().map(|part| part.replace(MODEL_SLOT, configured)).collect();
        match run_captured(probe, &args, &std::env::temp_dir(), None, PROBE_TIMEOUT) {
            Ok(result) if result.status.success() => {}
            Ok(_) => return Err(format!("availability probe failed{}", login_hint(executor))),
            Err(error) => return Err(format!("availability probe failed: {error:#}{}", login_hint(executor))),
        }
    }
    if needs_model && configured.contains(PATTERN_MARK) {
        return match_listed_model(executor, configured);
    }
    Ok(configured.to_string())
}

/// Resolve a model pattern against the ids the executor's model-listing command prints.
fn match_listed_model(executor: &Executor, pattern: &str) -> Result<String, String> {
    let Some((program, args)) = executor.models.split_first() else {
        return Err(format!("model pattern `{pattern}` needs a `models` listing command"));
    };
    let listing = match run_captured(program, args, &std::env::temp_dir(), None, PROBE_TIMEOUT) {
        Ok(result) if result.status.success() => result.stdout,
        Ok(_) => return Err(format!("listing models failed{}", login_hint(executor))),
        Err(error) => return Err(format!("listing models failed: {error:#}")),
    };
    pick_model(&listing, pattern).ok_or_else(|| format!("no listed model matches `{pattern}`"))
}

/// The first model id in `listing` (the first field of each line) that matches `pattern`.
fn pick_model(listing: &str, pattern: &str) -> Option<String> {
    listing
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .find(|id| crate::glob::matches(pattern, id))
        .map(str::to_string)
}

/// How to sign in to `executor`, as a suffix for a failed-probe message; empty when unknown.
fn login_hint(executor: &Executor) -> String {
    if executor.login.is_empty() {
        String::new()
    } else {
        format!("; if it is signed out, the user can sign in by running `{}`", executor.login)
    }
}

/// Run `executor` with `model` on `prompt` in `cwd` and return its stdout; errors on a non-zero
/// exit or timeout.
pub fn invoke(executor: &Executor, mode: Mode, model: &str, prompt: &str, cwd: &Path, timeout: Duration) -> Result<String> {
    let (argv, stdin) = render(mode.template(executor), prompt, model);
    let Some((program, args)) = argv.split_first() else {
        bail!("executor {} has no {} command", executor.name, mode.label());
    };
    let result = run_captured(program, args, cwd, stdin, timeout)?;
    if !result.status.success() {
        bail!("exited with {}: {}", result.status, tail(result.stderr.trim(), ERROR_TAIL_LINES));
    }
    Ok(result.stdout)
}

/// Fill a command template; the prompt goes on stdin unless the template names the prompt slot.
fn render<'a>(template: &[String], prompt: &'a str, model: &str) -> (Vec<String>, Option<&'a str>) {
    let in_argv = template.iter().any(|part| part.contains(PROMPT_SLOT));
    let argv = template.iter().map(|part| part.replace(MODEL_SLOT, model).replace(PROMPT_SLOT, prompt)).collect();
    (argv, if in_argv { None } else { Some(prompt) })
}

/// Whether `program` resolves to a file: as given when it contains a path separator, else via PATH.
fn on_path(program: &str) -> bool {
    if program.contains(std::path::MAIN_SEPARATOR) {
        return Path::new(program).is_file();
    }
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// An executor whose text command is `parts`.
    fn executor(parts: &[&str], levels: &[(Level, &str)]) -> Executor {
        Executor {
            name: "test".into(),
            text: parts.iter().map(|part| (*part).to_string()).collect(),
            edit: Vec::new(),
            probe: Vec::new(),
            models: Vec::new(),
            login: String::new(),
            levels: levels.iter().map(|(level, model)| (*level, (*model).to_string())).collect::<BTreeMap<_, _>>(),
        }
    }

    #[test]
    fn render_uses_stdin_unless_the_prompt_slot_is_named() {
        let piped = executor(&["tool", "--model", MODEL_SLOT], &[]);
        let (argv, stdin) = render(&piped.text, "do it", "m1");
        assert_eq!(argv, ["tool", "--model", "m1"]);
        assert_eq!(stdin, Some("do it"));
        let inline = executor(&["tool", "-p", PROMPT_SLOT], &[]);
        let (argv, stdin) = render(&inline.text, "do it", "");
        assert_eq!(argv, ["tool", "-p", "do it"]);
        assert_eq!(stdin, None);
    }

    #[test]
    fn resolve_reports_the_first_missing_requirement() {
        let no_edit = executor(&["cat"], &[]);
        assert!(resolve(&no_edit, Mode::Edit, Level::Low).expect_err("unsupported").contains("no edit command"));
        let no_model = executor(&["cat", MODEL_SLOT], &[(Level::High, "big")]);
        assert!(resolve(&no_model, Mode::Text, Level::Low).expect_err("no model").contains("no model"));
        assert_eq!(resolve(&no_model, Mode::Text, Level::High), Ok("big".to_string()));
        let missing = executor(&["swe-harness-no-such-program"], &[]);
        assert!(resolve(&missing, Mode::Text, Level::Low).expect_err("missing").contains("not found"));
        assert_eq!(resolve(&executor(&["cat"], &[]), Mode::Text, Level::Low), Ok(String::new()));
    }

    #[test]
    fn a_failing_probe_makes_the_executor_unavailable() {
        let mut probed = executor(&["cat"], &[]);
        probed.probe = vec!["false".to_string()];
        probed.login = "tool login".to_string();
        let reason = resolve(&probed, Mode::Text, Level::Low).expect_err("probe fails");
        assert!(reason.contains("probe") && reason.contains("`tool login`"));
    }

    #[test]
    fn a_model_pattern_resolves_against_the_live_listing() {
        let listing = "fam-2-high\tFam 2 (High)\nfam-2-xhigh\tFam 2 (XHigh)\nfam-2-low\tFam 2 (Low)\n";
        assert_eq!(pick_model(listing, "*-low").as_deref(), Some("fam-2-low"));
        assert_eq!(pick_model(listing, "*-high").as_deref(), Some("fam-2-high"));
        assert_eq!(pick_model(listing, "*-medium"), None);
        // End to end: the listing command's output picks the model; no match or no command is a reason.
        let mut listed = executor(&["cat", MODEL_SLOT], &[(Level::Low, "*-low"), (Level::High, "*-ultra")]);
        assert!(resolve(&listed, Mode::Text, Level::Low).expect_err("no listing command").contains("models"));
        listed.models = vec!["printf".to_string(), "fam-3-high\\tx\\nfam-3-low\\ty\\n".to_string()];
        assert_eq!(resolve(&listed, Mode::Text, Level::Low), Ok("fam-3-low".to_string()));
        assert!(resolve(&listed, Mode::Text, Level::High).expect_err("no match").contains("no listed model"));
    }

    #[test]
    fn invoke_returns_stdout_and_fails_on_a_bad_exit() {
        let cwd = std::env::temp_dir();
        let echo = executor(&["cat"], &[]);
        assert_eq!(invoke(&echo, Mode::Text, "", "hi", &cwd, Duration::from_secs(10)).expect("cat"), "hi");
        let failing = executor(&["false"], &[]);
        assert!(invoke(&failing, Mode::Text, "", "hi", &cwd, Duration::from_secs(10)).is_err());
    }
}
