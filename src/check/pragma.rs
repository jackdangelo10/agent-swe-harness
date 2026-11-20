//! Parsing of `harness:allow` pragmas that justify flag-tier findings.
//!
//! A flag passes only with a recorded justification. A file justifies a flag by carrying
//! a comment containing `harness:allow <rule_id>`, optionally with a `reason=...` note.
//! Block-tier findings ignore these pragmas, since they are non-negotiable.

use std::collections::HashSet;

/// The marker that introduces an allow pragma.
const MARKER: &str = "harness:allow";

/// Collect the rule ids a file marks as allowed via `harness:allow <rule_id>` pragmas.
pub fn allowed_rules(content: &str) -> HashSet<&str> {
    let mut allowed = HashSet::new();
    // Inspect each line for the marker and take the token that follows it.
    for line in content.lines() {
        if let Some(rest) = line.split(MARKER).nth(1) {
            // The rule id is the first whitespace-delimited token after the marker.
            if let Some(id) = rest.split_whitespace().next() {
                allowed.insert(id);
            }
        }
    }
    allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_an_allowed_rule() {
        // A pragma names the rule it allows.
        let allowed = allowed_rules("// harness:allow file_length reason=generated\ncode\n");
        assert!(allowed.contains("file_length"));
    }

    #[test]
    fn empty_without_a_pragma() {
        // Ordinary source allows nothing.
        assert!(allowed_rules("let x = 1;\n").is_empty());
    }
}
