//! Language detection and comment syntax, used by the language-aware checks.

use std::path::Path;

/// A source language the harness understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Language {
    /// TypeScript or JavaScript.
    TypeScript,
    /// Python.
    Python,
    /// Rust.
    Rust,
    /// Go.
    Go,
    /// GDScript (Godot).
    GdScript,
}

impl Language {
    /// Detect the language of a file from its extension, if recognized.
    ///
    /// Returns `None` for extensions the harness does not model.
    pub fn from_path(path: &Path) -> Option<Language> {
        // Read the lowercase extension, bailing out if there is none.
        let ext = path.extension()?.to_str()?;
        // Map the extension to a known language.
        match ext {
            "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => Some(Language::TypeScript),
            "py" | "pyi" => Some(Language::Python),
            "rs" => Some(Language::Rust),
            "go" => Some(Language::Go),
            "gd" => Some(Language::GdScript),
            _ => None,
        }
    }

    /// The prefixes that begin a line or doc comment in this language.
    ///
    /// Used to decide whether a file opens with a module blurb.
    pub fn comment_prefixes(self) -> &'static [&'static str] {
        match self {
            Language::TypeScript => &["///", "//!", "/**", "/*", "//", "*"],
            Language::Python => &["\"\"\"", "'''", "#"],
            Language::Rust => &["///", "//!", "/**", "/*", "//", "*"],
            Language::Go => &["/**", "/*", "//", "*"],
            Language::GdScript => &["##", "#"],
        }
    }

    /// The canonical lowercase name of the language, used as a config and export key.
    pub fn name(self) -> &'static str {
        match self {
            Language::TypeScript => "typescript",
            Language::Python => "python",
            Language::Rust => "rust",
            Language::Go => "go",
            Language::GdScript => "gdscript",
        }
    }
}
