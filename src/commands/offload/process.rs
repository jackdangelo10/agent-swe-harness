//! Running a child process with a deadline and file-backed input and output.
//!
//! Output goes to files rather than pipes, so a chatty or hung child can never block the
//! harness on a full pipe, and a timeout only has to kill the child and read what it wrote.
//! A killed child's own descendants are not tracked and may outlive it.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

/// How often a running child is polled for exit.
const POLL: Duration = Duration::from_millis(100);

/// Set in every child's environment so a tool the router started cannot route work again.
pub const NESTED_ENV: &str = "SWE_HARNESS_OFFLOADED";

/// Distinguishes the capture files of successive runs within one harness process.
static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// What a finished child produced.
pub struct Captured {
    /// The child's exit status.
    pub status: ExitStatus,
    /// Everything the child wrote to stdout.
    pub stdout: String,
    /// Everything the child wrote to stderr.
    pub stderr: String,
}

/// The temp files one captured run reads and writes, removed on drop.
struct CaptureFiles {
    /// The prompt fed to the child's stdin.
    stdin: PathBuf,
    /// Where the child's stdout is written.
    stdout: PathBuf,
    /// Where the child's stderr is written.
    stderr: PathBuf,
}

impl CaptureFiles {
    /// Name a fresh set of capture files under the system temp directory.
    fn new() -> Self {
        let run = RUN_COUNTER.fetch_add(1, Ordering::Relaxed);
        let stem = format!("swe-harness-offload-{}-{run}", std::process::id());
        let path = |suffix: &str| std::env::temp_dir().join(format!("{stem}.{suffix}"));
        Self { stdin: path("in"), stdout: path("out"), stderr: path("err") }
    }
}

impl Drop for CaptureFiles {
    /// Remove the capture files; a leftover temp file is not worth failing the run for.
    fn drop(&mut self) {
        for path in [&self.stdin, &self.stdout, &self.stderr] {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Run a program in `cwd`, feeding `stdin` if given, and return its status and captured output.
///
/// Errors when the program cannot be started or does not finish within `timeout`.
pub fn run_captured(program: &str, args: &[String], cwd: &Path, stdin: Option<&str>, timeout: Duration) -> Result<Captured> {
    let files = CaptureFiles::new();
    // Stage the input as a file so a large prompt cannot deadlock against the child's output.
    let input = match stdin {
        Some(text) => {
            std::fs::write(&files.stdin, text).context("staging the child's input")?;
            Stdio::from(File::open(&files.stdin).context("opening the child's input")?)
        }
        None => Stdio::null(),
    };
    let mut child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env(NESTED_ENV, "1")
        .stdin(input)
        .stdout(File::create(&files.stdout).context("creating the stdout capture")?)
        .stderr(File::create(&files.stderr).context("creating the stderr capture")?)
        .spawn()
        .with_context(|| format!("starting {program}"))?;
    let status = wait_deadline(&mut child, timeout).with_context(|| format!("running {program}"))?;
    // Read what the child wrote; invalid UTF-8 is replaced, not treated as a failure.
    let read = |path: &Path| -> Result<String> {
        Ok(String::from_utf8_lossy(&std::fs::read(path).with_context(|| format!("reading {}", path.display()))?).into_owned())
    };
    Ok(Captured { status, stdout: read(&files.stdout)?, stderr: read(&files.stderr)? })
}

/// Wait for a child to exit, killing it and failing once `timeout` has passed.
pub fn wait_deadline(child: &mut Child, timeout: Duration) -> Result<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        // Return as soon as the child has exited.
        if let Some(status) = child.try_wait().context("polling the child")? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            // Stop the child and reap it before reporting the timeout.
            child.kill().context("killing the timed-out child")?;
            child.wait().context("reaping the timed-out child")?;
            bail!("timed out after {}s", timeout.as_secs());
        }
        std::thread::sleep(POLL);
    }
}

/// The last `count` lines of `text`, for a bounded report of a long log.
pub fn tail(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_output_and_feeds_stdin() {
        let cwd = std::env::temp_dir();
        let out = run_captured("cat", &[], &cwd, Some("hello"), Duration::from_secs(10)).expect("run cat");
        assert!(out.status.success());
        assert_eq!(out.stdout, "hello");
    }

    #[test]
    fn a_slow_child_times_out() {
        let cwd = std::env::temp_dir();
        let error = run_captured("sleep", &["5".to_string()], &cwd, None, Duration::from_millis(200));
        assert!(format!("{:#}", error.err().expect("must time out")).contains("timed out"));
    }

    #[test]
    fn tail_keeps_the_last_lines() {
        assert_eq!(tail("a\nb\nc", 2), "b\nc");
        assert_eq!(tail("a", 5), "a");
    }
}
