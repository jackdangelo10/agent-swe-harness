//! Check: flag directories that have grown too many sibling files.

use std::path::Path;

use crate::check::RawFinding;
use crate::config::HarnessConfig;

/// Default maximum sibling files before a directory should nest by feature.
const DEFAULT_MAX_FILES: usize = 12;

/// Flag `dir` when it directly contains more than the configured number of files.
///
/// Only immediate child files are counted; subdirectories do not count, so nesting by
/// feature is the way to resolve a finding.
pub fn check(dir: &Path, config: &HarnessConfig) -> Vec<RawFinding> {
    // Resolve the limit from config, falling back to the default.
    let max = config
        .rule("dir_file_count")
        .and_then(|settings| settings.max_files)
        .unwrap_or(DEFAULT_MAX_FILES);
    // Count immediate child files, ignoring subdirectories.
    let count = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().map(|kind| kind.is_file()).unwrap_or(false))
            .count(),
        Err(_) => return Vec::new(),
    };
    if count > max {
        vec![RawFinding {
            rule_id: "dir_file_count",
            line: None,
            message: format!(
                "directory holds {count} files, over the limit of {max}; consider nesting by feature"
            ),
        }]
    } else {
        Vec::new()
    }
}
