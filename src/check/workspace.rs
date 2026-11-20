//! Check: transient agent files must live under the workspace directory.
//!
//! The signal is deliberately narrow to avoid false positives: only Markdown files whose
//! names match a transient pattern, and only when they sit outside the workspace and are
//! not a known durable document.

use std::path::Path;

use crate::check::RawFinding;
use crate::config::HarnessConfig;

/// Filename stems that indicate transient agent output.
const TRANSIENT_PREFIXES: &[&str] = &["plan", "scratch", "brainstorm", "todo"];

/// Filename endings that indicate transient agent output.
const TRANSIENT_SUFFIXES: &[&str] = &["-summary.md", "-handoff.md", "-notes.md", "-plan.md"];

/// Flag a transient-looking Markdown file located outside the workspace directory.
pub fn check(path: &Path, config: &HarnessConfig) -> Vec<RawFinding> {
    // When transient files are allowed outside the workspace, this check is a no-op.
    if config.workspace.allow_transient_outside {
        return Vec::new();
    }
    let workspace = config.workspace.dir.as_str();
    // Files already under the workspace are exactly where they should be.
    if path_contains_component(path, workspace) {
        return Vec::new();
    }
    // Only Markdown files are considered transient agent output.
    let name = match path.file_name().and_then(|value| value.to_str()) {
        Some(value) => value.to_lowercase(),
        None => return Vec::new(),
    };
    if !name.ends_with(".md") {
        return Vec::new();
    }
    // Known durable documents are exempt by name.
    if is_durable_doc(&name) {
        return Vec::new();
    }
    // Flag when the name matches a transient prefix or suffix.
    let looks_transient = TRANSIENT_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
        || TRANSIENT_PREFIXES.iter().any(|prefix| name.starts_with(prefix));
    if looks_transient {
        vec![RawFinding {
            rule_id: "transient_workspace",
            line: None,
            message: format!("transient file '{name}' should live under {workspace}/"),
        }]
    } else {
        Vec::new()
    }
}

/// Whether a known durable, committed document is exempt from the transient check.
fn is_durable_doc(name: &str) -> bool {
    matches!(
        name,
        "readme.md"
            | "design.md"
            | "claude.md"
            | "agents.md"
            | "changelog.md"
            | "contributing.md"
            | "license.md"
    )
}

/// Whether any component of `path` equals `needle`.
fn path_contains_component(path: &Path, needle: &str) -> bool {
    path.components()
        .any(|component| component.as_os_str().to_str() == Some(needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn flags_a_plan_outside_the_workspace() {
        // A plan Markdown file in the repo root is misplaced.
        let findings = check(&PathBuf::from("plan-phase2.md"), &HarnessConfig::default());
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn allows_a_plan_inside_the_workspace() {
        // The same file under the workspace is fine.
        let path = PathBuf::from("ai_workspace/briefs/plan-phase2.md");
        assert!(check(&path, &HarnessConfig::default()).is_empty());
    }

    #[test]
    fn ignores_durable_docs() {
        // README is a durable document, never transient.
        assert!(check(&PathBuf::from("README.md"), &HarnessConfig::default()).is_empty());
    }
}
