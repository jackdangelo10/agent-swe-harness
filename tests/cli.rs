//! End-to-end tests that drive the built swe-harness binary.
//!
//! These exercise the whole pipeline (argument parsing, walking, checks, exit codes) rather
//! than individual functions, complementing the per-module unit tests.

use std::path::PathBuf;
use std::process::Command;

/// The path to the compiled binary under test, provided by Cargo.
fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_swe-harness")
}

/// A unique temporary directory for a test, tagged to avoid collisions.
fn temp_dir(tag: &str) -> PathBuf {
    let mut dir = std::env::temp_dir();
    dir.push(format!("swe-harness-it-{tag}-{}", std::process::id()));
    dir
}

/// Remove a temporary directory, ignoring errors.
fn cleanup(dir: &PathBuf) {
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn init_then_check_passes() {
    // Scaffold a fresh harness into a temp directory.
    let dir = temp_dir("init-check");
    cleanup(&dir);
    let init = Command::new(binary())
        .args(["init", dir.to_str().unwrap()])
        .status()
        .expect("run init");
    assert!(init.success(), "init should succeed");
    // The scaffolded repo must pass its own gate.
    let check = Command::new(binary())
        .args(["check", dir.to_str().unwrap()])
        .status()
        .expect("run check");
    assert!(check.success(), "a freshly initialized repo should pass check");
    cleanup(&dir);
}

#[test]
fn check_fails_on_a_blocking_finding() {
    // Create a file with an emoji, which is a blocking finding.
    let dir = temp_dir("bad-emoji");
    cleanup(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let smiley = '\u{1F600}';
    std::fs::write(dir.join("bad.rs"), format!("//! module\nfn f() {{ let _ = \"{smiley}\"; }}\n"))
        .expect("write bad file");
    // The check must fail on the blocking finding.
    let check = Command::new(binary())
        .args(["check", dir.to_str().unwrap()])
        .status()
        .expect("run check");
    assert!(!check.success(), "check should fail on an emoji");
    cleanup(&dir);
}
