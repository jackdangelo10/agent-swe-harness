//! Gathering source files for the checks and the scorecard.
//!
//! Walks the input paths once, reads each text file, and classifies it by language, so
//! `check` and `score` work from the same traversal instead of each walking the tree.

use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::config::HarnessConfig;
use crate::lang::Language;

/// A source file read from disk, with its detected language.
pub struct SourceFile {
    /// The file's path, as walked.
    pub path: PathBuf,
    /// The file's full text content.
    pub content: String,
    /// The detected language, or `None` when the extension is unknown.
    pub language: Option<Language>,
}

/// Build a `SourceFile` fixture from a path and content, detecting the language from the path.
///
/// Shared by the tests across modules so the construction is defined once.
#[cfg(test)]
pub(crate) fn source_file(path: &str, content: &str) -> SourceFile {
    SourceFile { path: PathBuf::from(path), content: content.to_string(), language: Language::from_path(Path::new(path)) }
}

/// The result of walking the inputs: readable files and the directories seen.
pub struct Walk {
    /// Every readable text file found.
    pub files: Vec<SourceFile>,
    /// Every directory visited, for directory-level checks.
    pub dirs: Vec<PathBuf>,
}

/// Walk `paths`, pruning ignored directories, and return readable files and directories.
///
/// Binary and unreadable files are silently skipped, since the checks operate on text.
pub fn gather(paths: &[PathBuf], config: &HarnessConfig) -> Walk {
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    // Walk each requested path, pruning ignored directories as we descend.
    for root in paths {
        let walker = WalkDir::new(root)
            .into_iter()
            .filter_entry(|entry| !is_ignored(entry.path(), config));
        for entry in walker.filter_map(|entry| entry.ok()) {
            let path = entry.path();
            if entry.file_type().is_dir() {
                // Record directories for directory-level checks.
                dirs.push(path.to_path_buf());
            } else if entry.file_type().is_file() && selected(path, config) {
                // Read as text, skipping anything that is not valid UTF-8.
                if let Ok(content) = std::fs::read_to_string(path) {
                    files.push(SourceFile {
                        path: path.to_path_buf(),
                        content,
                        language: Language::from_path(path),
                    });
                }
            }
        }
    }
    Walk { files, dirs }
}

/// Whether a file passes the configured include/exclude globs.
///
/// With no `include` globs, every walked file is eligible; `exclude` globs then drop
/// generated or vendored files. Paths are matched forward-slash separated and without a
/// leading `./`, so patterns like `src/**` and `**/*.gen.ts` behave as written.
fn selected(path: &Path, config: &HarnessConfig) -> bool {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let relative = normalized.strip_prefix("./").unwrap_or(&normalized);
    let files = &config.files;
    // An empty include list means every file is eligible; otherwise one must match.
    let included = files.include.is_empty() || files.include.iter().any(|glob| crate::glob::matches(glob, relative));
    // An exclude match drops the file regardless of include.
    let excluded = files.exclude.iter().any(|glob| crate::glob::matches(glob, relative));
    included && !excluded
}

/// Whether `path` is inside a directory the harness should not descend into.
pub fn is_ignored(path: &Path, config: &HarnessConfig) -> bool {
    // Build-output, VCS, and dependency directories are never checked.
    const IGNORED: &[&str] = &[
        ".git",
        "target",
        "node_modules",
        ".claude",
        "dist",
        "build",
        ".venv",
        "__pycache__",
        ".mypy_cache",
        ".pytest_cache",
        ".godot",
    ];
    // Prune when any path component is an ignored directory name.
    for component in path.components() {
        if let Some(name) = component.as_os_str().to_str() {
            if IGNORED.contains(&name) {
                return true;
            }
        }
    }
    // Prune the transient workspace subdirectories.
    let workspace = &config.workspace.dir;
    let text = path.to_string_lossy();
    text.contains(&format!("{workspace}/scratch"))
        || text.contains(&format!("{workspace}/history"))
        || text.contains(&format!("{workspace}/verification"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// include/exclude globs select which walked files count as code.
    #[test]
    fn globs_select_files() {
        let mut config = HarnessConfig::default();
        // An exclude glob drops generated files; everything else is still eligible.
        config.files.exclude = vec!["gen/**".to_string()];
        assert!(selected(Path::new("./src/a.rs"), &config));
        assert!(!selected(Path::new("./gen/b.rs"), &config));
        // With an include list, only matching files are eligible.
        config.files.include = vec!["src/**".to_string()];
        assert!(selected(Path::new("src/a.rs"), &config));
        assert!(!selected(Path::new("tests/a.rs"), &config));
    }
}
