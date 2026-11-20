//! Check: task briefs must not carry unresolved ambiguities.
//!
//! This is the plan-time gate's bridge into the edit-time check. A brief records open
//! questions as unchecked `- [ ]` items; while any remain, implementation should pause and
//! the question should go to the user. The check scans the workspace briefs and flags each
//! brief that still has an open item.

use std::path::Path;

use crate::check::{Located, RawFinding};

/// Scan the briefs under `workspace` and flag any with an unresolved ambiguity.
pub fn check(workspace: &str) -> Vec<Located> {
    let dir = format!("{workspace}/briefs");
    let mut located = Vec::new();
    // Read the briefs directory; absence simply means no briefs to check.
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(_) => return located,
    };
    for entry in entries.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        let name = file_name_lower(&path);
        // Only real briefs are checked; the template is skipped.
        if !name.ends_with(".md") || name.contains("_template") {
            continue;
        }
        let content = match std::fs::read_to_string(&path) {
            Ok(content) => content,
            Err(_) => continue,
        };
        // An open ambiguity is an unchecked checkbox anywhere in the brief.
        if let Some(line) = content.lines().position(|l| l.trim_start().starts_with("- [ ]")) {
            located.push(Located {
                path,
                finding: RawFinding {
                    rule_id: "interview_ambiguity",
                    line: Some(line + 1),
                    message: "brief has an unresolved ambiguity; resolve it or forward the question to the user before implementing".to_string(),
                },
            });
        }
    }
    located
}

/// The lowercased final path component, for name matching.
fn file_name_lower(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_lowercase()
}
