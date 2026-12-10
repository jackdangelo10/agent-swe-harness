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
    // The live Claude Code layer is scaffolded, not just the config and docs.
    assert!(dir.join(".claude/settings.json").exists(), "init writes the hook settings");
    assert!(
        dir.join(".claude/skills/swe-verify/SKILL.md").exists(),
        "init writes the verification swarm skill"
    );
    // The transient, per-working-tree paths are gitignored.
    let gitignore = std::fs::read_to_string(dir.join(".gitignore")).expect("gitignore written");
    assert!(
        gitignore.contains("ai_workspace/verification/"),
        "init gitignores the verdict records"
    );
    // The scaffolded repo must pass its own gate.
    let check = Command::new(binary())
        .args(["check", dir.to_str().unwrap()])
        .status()
        .expect("run check");
    assert!(check.success(), "a freshly initialized repo should pass check");
    cleanup(&dir);
}

/// Every generated Claude command resolves the installed executable in a minimal POSIX shell.
#[cfg(unix)]
#[test]
fn generated_hooks_run_without_cargo_on_path() {
    let home = temp_dir("hook home");
    let project = home.join("project");
    let bin = home.join(".cargo/bin");
    cleanup(&home);
    std::fs::create_dir_all(&bin).expect("create Cargo bin directory");
    std::os::unix::fs::symlink(binary(), bin.join("swe-harness")).expect("install test binary");
    assert!(Command::new(binary()).arg("init").arg(&project).status().unwrap().success());
    let text = std::fs::read_to_string(project.join(".claude/settings.json")).unwrap();
    let settings: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut count = 0;
    for entries in settings["hooks"].as_object().unwrap().values() {
        for entry in entries.as_array().unwrap() {
            for hook in entry["hooks"].as_array().unwrap() {
                let command = hook["command"].as_str().unwrap();
                let result = Command::new("/bin/sh")
                    .env_clear().env("HOME", &home).env("PATH", "/usr/bin:/bin")
                    .current_dir(&project).arg("-c").arg(format!("{command} --help"))
                    .output().expect("run generated hook");
                assert!(result.status.success(), "{command}: {}", String::from_utf8_lossy(&result.stderr));
                count += 1;
            }
        }
    }
    assert_eq!(count, 5);
    cleanup(&home);
}

#[test]
fn uninstall_reverses_init() {
    // Scaffold, then uninstall, and confirm the harness files are gone.
    let dir = temp_dir("uninstall");
    cleanup(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    // A pre-existing .gitignore the user owns, which uninstall must preserve.
    std::fs::write(dir.join(".gitignore"), "node_modules/\n").expect("seed gitignore");
    let init = Command::new(binary())
        .args(["init", dir.to_str().unwrap()])
        .status()
        .expect("run init");
    assert!(init.success(), "init should succeed");
    assert!(dir.join("CLAUDE.md").exists(), "init writes CLAUDE.md");
    assert!(dir.join("rules/rules.toml").exists(), "init writes the rules");
    // Uninstall and verify removal.
    let uninstall = Command::new(binary())
        .args(["uninstall", dir.to_str().unwrap()])
        .status()
        .expect("run uninstall");
    assert!(uninstall.success(), "uninstall should succeed");
    assert!(!dir.join("CLAUDE.md").exists(), "uninstall removes CLAUDE.md");
    assert!(!dir.join("rules/rules.toml").exists(), "uninstall removes the rules");
    assert!(
        !dir.join(".claude/settings.json").exists(),
        "a settings file of only harness hooks is removed"
    );
    // The user's own gitignore content survives.
    let gitignore = std::fs::read_to_string(dir.join(".gitignore")).expect("gitignore kept");
    assert!(gitignore.contains("node_modules/"), "the user's gitignore lines are preserved");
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
