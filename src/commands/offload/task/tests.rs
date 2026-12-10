//! Tests for offload task routing, using shell scripts as stand-in executors.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::*;
use crate::commands::verify::init_test_repo;
use crate::config::{Level, OffloadConfig};

/// An executor that runs `script` under `sh -c` for both text and edit tasks.
fn scripted(name: &str, script: &str) -> Executor {
    let command = vec!["sh".to_string(), "-c".to_string(), script.to_string()];
    Executor { name: name.into(), text: command.clone(), edit: command, probe: Vec::new(), models: Vec::new(), login: String::new(), levels: BTreeMap::new() }
}

/// Task arguments for `kind` with a fixed instruction.
fn task(kind: TaskKind) -> OffloadTaskArgs {
    OffloadTaskArgs { kind, instruction: "do the thing".into(), level: Level::Low, input: Vec::new(), dry_run: false }
}

/// A config over `executors`, rooted at a fresh throwaway git repository.
fn config(tag: &str, executors: Vec<Executor>) -> HarnessConfig {
    let base: PathBuf = std::env::temp_dir().join(format!("swe-harness-offload-task-{tag}-{}", std::process::id()));
    init_test_repo(&base);
    HarnessConfig { base_dir: base, offload: OffloadConfig { executor: executors, ..OffloadConfig::default() }, ..HarnessConfig::default() }
}

#[test]
fn accept_requires_output_no_refusal_and_done_for_edits() {
    assert!(accept(Mode::Text, "a message").is_ok());
    assert!(accept(Mode::Text, "  \n").is_err());
    assert!(accept(Mode::Text, "CANNOT: no diff supplied").is_err());
    assert!(accept(Mode::Edit, "moved a.py\nDONE\n").is_ok());
    assert!(accept(Mode::Edit, "moved a.py").is_err());
    assert!(accept(Mode::Edit, "CANNOT: ambiguous\nDONE").is_err());
}

#[test]
fn build_prompt_includes_inputs_and_refuses_oversize_or_empty() {
    let input = std::env::temp_dir().join(format!("swe-harness-offload-input-{}", std::process::id()));
    std::fs::write(&input, "the diff").expect("write input");
    let prompt = build_prompt(TaskKind::Draft, "write it", std::slice::from_ref(&input), 10_000).expect("prompt");
    assert!(prompt.contains("write it") && prompt.contains("the diff"));
    assert!(build_prompt(TaskKind::Draft, "write it", std::slice::from_ref(&input), 10).is_err());
    assert!(build_prompt(TaskKind::Draft, "  ", &[], 10_000).is_err());
    let _ = std::fs::remove_file(&input);
}

#[test]
fn text_task_falls_through_failed_executors_to_the_first_success() {
    let silent = scripted("silent", "cat >/dev/null");
    let refusing = scripted("refusing", "cat >/dev/null; echo 'CANNOT: nope'");
    let working = scripted("working", "cat >/dev/null; echo drafted");
    let config = config("text", vec![silent, refusing, working]);
    assert!(run(&config, &task(TaskKind::Draft)).expect("route"));
    let _ = std::fs::remove_dir_all(config.repo_root());
}

#[test]
fn nothing_available_or_disabled_reports_not_offloaded() {
    let mut config = config("none", vec![scripted("broken", "exit 3")]);
    assert!(!run(&config, &task(TaskKind::Digest)).expect("route"));
    config.offload.enabled = false;
    assert!(!run(&config, &task(TaskKind::Digest)).expect("route"));
    let _ = std::fs::remove_dir_all(config.repo_root());
}

#[test]
fn edit_task_succeeds_only_with_done_and_stops_after_a_partial_change() {
    // A clean edit that ends with DONE succeeds.
    let good = config("edit-ok", vec![scripted("good", "cat >/dev/null; mv f.txt g.txt; echo moved; echo DONE")]);
    assert!(run(&good, &task(TaskKind::Move)).expect("route"));
    assert!(good.repo_root().join("g.txt").is_file());
    let _ = std::fs::remove_dir_all(good.repo_root());
    // A failed executor that touched the tree ends the walk: the second executor never runs.
    let partial = config("edit-partial", vec![
        scripted("partial", "cat >/dev/null; echo junk > f.txt; echo gave up"),
        scripted("second", "cat >/dev/null; touch second-ran; echo DONE"),
    ]);
    assert!(!run(&partial, &task(TaskKind::Replace)).expect("route"));
    assert!(!partial.repo_root().join("second-ran").exists());
    let _ = std::fs::remove_dir_all(partial.repo_root());
}

#[test]
fn an_executor_that_commits_is_a_hard_error() {
    let committing = scripted("committing", "cat >/dev/null; echo x > f.txt; git commit -qam sneaky; echo DONE");
    let config = config("edit-refs", vec![committing]);
    let error = run(&config, &task(TaskKind::Move)).expect_err("ref move must fail");
    assert!(format!("{error:#}").contains("git refs"));
    let _ = std::fs::remove_dir_all(config.repo_root());
}
