//! Check: every source file opens with a module blurb comment.

use crate::check::RawFinding;
use crate::lang::Language;

/// Require the first meaningful line of `content` to begin a comment in `language`.
///
/// Blank lines and a leading shebang are skipped, and a GDScript file's idiomatic opening -
/// `class_name`/`extends`/annotations/`preload` consts - is allowed before the blurb. An empty
/// file (or one that is only a GDScript preamble) produces no finding, since there is nothing to
/// document.
pub fn check(content: &str, language: Language) -> Vec<RawFinding> {
    let prefixes = language.comment_prefixes();
    // Find the first meaningful line and judge whether it opens a comment.
    for line in content.lines() {
        let trimmed = line.trim_start();
        // Skip blank lines and an interpreter shebang.
        if trimmed.is_empty() || trimmed.starts_with("#!") {
            continue;
        }
        // GDScript opens with declarations before any doc; allow that preamble.
        if language == Language::GdScript && is_gdscript_preamble(trimmed) {
            continue;
        }
        // The first meaningful line must start with a comment prefix.
        if prefixes.iter().any(|prefix| trimmed.starts_with(prefix)) {
            return Vec::new();
        }
        // It is code, so the file has no opening blurb.
        return vec![RawFinding {
            rule_id: "module_blurb",
            line: Some(1),
            message: "file does not open with a module blurb comment".to_string(),
        }];
    }
    // The file is empty, blank, or only a GDScript preamble.
    Vec::new()
}

/// Whether a trimmed GDScript line is part of the idiomatic file preamble that may precede the
/// blurb: a `class_name`/`extends` declaration, an `@annotation` (`@tool`, `@icon`, ...), or a
/// `const ... = preload(...)` dependency.
fn is_gdscript_preamble(trimmed: &str) -> bool {
    // A trailing space keeps `extends`/`class_name` from matching an unrelated identifier prefix;
    // both keywords always take an operand (`extends Node`, `class_name Enemy`).
    trimmed.starts_with("class_name ")
        || trimmed.starts_with("extends ")
        || trimmed.starts_with('@')
        || (trimmed.starts_with("const ") && trimmed.contains("preload"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_a_rust_module_doc() {
        // A `//!` module doc comment satisfies the blurb requirement.
        assert!(check("//! does a thing\nfn main() {}\n", Language::Rust).is_empty());
    }

    #[test]
    fn flags_code_first() {
        // Code on the first meaningful line is a missing blurb.
        let findings = check("fn main() {}\n", Language::Rust);
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn skips_python_shebang() {
        // A shebang is skipped; the docstring that follows is the blurb.
        let content = "#!/usr/bin/env python3\n\"\"\"module doc\"\"\"\n";
        assert!(check(content, Language::Python).is_empty());
    }

    #[test]
    fn gdscript_blurb_after_preamble_passes() {
        // The idiomatic opening (annotations, extends, class_name, preload) precedes the blurb.
        let content = "@tool\nclass_name Enemy\nextends CharacterBody2D\nconst Bullet = preload(\"bullet.gd\")\n## An enemy that chases the player.\nfunc _ready():\n    pass\n";
        assert!(check(content, Language::GdScript).is_empty());
    }

    #[test]
    fn gdscript_without_a_blurb_is_flagged() {
        // Preamble then code, with no blurb comment anywhere, is still a missing blurb.
        let content = "extends Node\nfunc do_work():\n    return 1\n";
        assert_eq!(check(content, Language::GdScript).len(), 1);
    }
}
