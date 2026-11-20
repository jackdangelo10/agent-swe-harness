//! Check: every source file opens with a module blurb comment.

use crate::check::RawFinding;
use crate::lang::Language;

/// Require the first meaningful line of `content` to begin a comment in `language`.
///
/// Blank lines and a leading shebang are skipped. An empty file produces no finding,
/// since there is nothing to document.
pub fn check(content: &str, language: Language) -> Vec<RawFinding> {
    let prefixes = language.comment_prefixes();
    // Find the first meaningful line and judge whether it opens a comment.
    for line in content.lines() {
        let trimmed = line.trim_start();
        // Skip blank lines and an interpreter shebang.
        if trimmed.is_empty() || trimmed.starts_with("#!") {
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
    // The file is empty or blank.
    Vec::new()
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
}
