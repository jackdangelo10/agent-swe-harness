//! `offload exec`: run a command with no model, wait for it, and report a bounded result.
//!
//! Waiting on a test suite or build needs no model at all. This runs the command directly,
//! keeps the full log in the workspace scratch directory, and prints only the exit status and
//! the last lines, so the caller's context is not filled with output it will not read.

use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};

use super::process::{tail, wait_deadline};
use crate::config::HarnessConfig;

/// The workspace subdirectory that holds `offload exec` logs.
const LOG_DIR: &str = "scratch/offload";

/// Run `command`, wait up to the timeout, and print its status, log path, and log tail.
///
/// Returns whether the command exited successfully.
pub fn run(config: &HarnessConfig, timeout: Option<u64>, command: &[String]) -> Result<bool> {
    let Some((program, args)) = command.split_first() else {
        bail!("offload exec needs a command to run");
    };
    // Git must run directly so the commit and merge guards see the real command.
    if Path::new(program).file_name().and_then(|name| name.to_str()) == Some("git") {
        bail!("run git directly, not through offload exec, so the commit and merge guards apply");
    }
    let dir = config.repo_root().join(&config.workspace.dir).join(LOG_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).context("reading the clock")?.as_secs();
    let log = dir.join(format!("exec-{stamp}-{}.log", std::process::id()));
    // Interleave stdout and stderr into one log, as a terminal would show them.
    let out = File::create(&log).with_context(|| format!("creating {}", log.display()))?;
    let err = out.try_clone().context("sharing the log between stdout and stderr")?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .with_context(|| format!("starting {program}"))?;
    let limit = Duration::from_secs(timeout.unwrap_or(config.offload.timeout_secs));
    let outcome = wait_deadline(&mut child, limit);
    // Report the log even on a timeout: what ran before the deadline is the useful part.
    let text = String::from_utf8_lossy(&std::fs::read(&log).with_context(|| format!("reading {}", log.display()))?).into_owned();
    match &outcome {
        Ok(status) => println!("exit: {status}"),
        Err(error) => println!("exit: {error:#}"),
    }
    println!("log: {} ({} lines)", log.display(), text.lines().count());
    println!("{}", tail(&text, config.offload.tail_lines));
    Ok(outcome.map(|status| status.success()).unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config rooted at a fresh temp directory.
    fn config(tag: &str) -> HarnessConfig {
        let base = std::env::temp_dir().join(format!("swe-harness-offload-exec-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("create base");
        HarnessConfig { base_dir: base, ..HarnessConfig::default() }
    }

    #[test]
    fn reports_success_and_failure_and_keeps_the_log() {
        let config = config("status");
        assert!(run(&config, None, &["true".to_string()]).expect("run true"));
        assert!(!run(&config, None, &["false".to_string()]).expect("run false"));
        let logs = config.repo_root().join(&config.workspace.dir).join(LOG_DIR);
        assert!(std::fs::read_dir(&logs).expect("log dir").count() >= 1);
        let _ = std::fs::remove_dir_all(config.repo_root());
    }

    #[test]
    fn refuses_git_and_times_out_a_hung_command() {
        let config = config("guards");
        assert!(run(&config, None, &["git".to_string(), "status".to_string()]).is_err());
        assert!(run(&config, None, &["/usr/bin/git".to_string(), "status".to_string()]).is_err());
        assert!(!run(&config, Some(0), &["sleep".to_string(), "5".to_string()]).expect("timeout is a failed run"));
        let _ = std::fs::remove_dir_all(config.repo_root());
    }
}
