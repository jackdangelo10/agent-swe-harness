//! Check: errors must not be silently swallowed.
//!
//! Conservative, high-precision heuristics per language: a Python `except` whose only body is
//! `pass`, an empty `catch { }` in TypeScript or JavaScript, and a Go `if err != nil { }` whose
//! body is empty (the error is checked, then nothing is done). Anything less clear is left alone,
//! since this is a blocking rule and a false positive would reject a commit.

use crate::check::RawFinding;
use crate::lang::Language;

/// Flag clearly swallowed errors in `content`, dispatching by language.
pub fn check(content: &str, language: Option<Language>) -> Vec<RawFinding> {
    match language {
        Some(Language::Python) => python_swallows(content),
        Some(Language::TypeScript) => empty_catches(content),
        Some(Language::Go) => go_swallows(content),
        _ => Vec::new(),
    }
}

/// Flag a Python `except ...:` whose next meaningful line is a bare `pass`.
fn python_swallows(content: &str) -> Vec<RawFinding> {
    let lines: Vec<&str> = content.lines().collect();
    let mut findings = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        // Match an except clause, bare or typed, that opens a block.
        if trimmed == "except:" || (trimmed.starts_with("except") && trimmed.ends_with(':')) {
            // The body swallows the error when its first meaningful line is `pass`.
            if let Some(next) = lines.iter().skip(index + 1).find(|l| !l.trim().is_empty()) {
                if next.trim() == "pass" {
                    findings.push(RawFinding {
                        rule_id: "swallowed_errors",
                        line: Some(index + 1),
                        message: "except block swallows the error with a bare pass".to_string(),
                    });
                }
            }
        }
    }
    findings
}

/// Flag an empty `catch { }` in TypeScript or JavaScript.
fn empty_catches(content: &str) -> Vec<RawFinding> {
    let bytes = content.as_bytes();
    let mut findings = Vec::new();
    let mut search_from = 0;
    // Scan every occurrence of the `catch` keyword.
    while let Some(relative) = content[search_from..].find("catch") {
        let index = search_from + relative;
        let after = index + "catch".len();
        // Require a word boundary before the keyword so identifiers do not match.
        let boundary_ok = index == 0 || !is_word_byte(bytes[index - 1]);
        if boundary_ok && empty_catch_at(content, bytes, after) {
            // Count newlines before the keyword to get its line number.
            let line = content[..index].bytes().filter(|&b| b == b'\n').count() + 1;
            findings.push(RawFinding {
                rule_id: "swallowed_errors",
                line: Some(line),
                message: "empty catch block swallows the error".to_string(),
            });
        }
        // Advance past this keyword to find the next one.
        search_from = after;
    }
    findings
}

/// Whether the content starting after a `catch` keyword is an empty block.
///
/// True when only an optional `(...)` binding and whitespace separate the keyword from a
/// `{ }` whose body is whitespace only.
fn empty_catch_at(content: &str, bytes: &[u8], after: usize) -> bool {
    // Find the opening brace of the catch body.
    let brace = match content[after..].find('{') {
        Some(relative) => after + relative,
        None => return false,
    };
    // Between the keyword and the brace, allow only a parenthesized binding and whitespace.
    let between = content[after..brace].trim();
    let shape_ok = between.is_empty() || (between.starts_with('(') && between.ends_with(')'));
    if !shape_ok {
        return false;
    }
    // The body is empty when the first non-whitespace after `{` is `}`.
    brace_body_is_empty(bytes, brace)
}

/// Whether the block opened by the `{` at `brace` has a whitespace-only body (`{ }`).
fn brace_body_is_empty(bytes: &[u8], brace: usize) -> bool {
    let mut cursor = brace + 1;
    while cursor < bytes.len() && (bytes[cursor] as char).is_whitespace() {
        cursor += 1;
    }
    cursor < bytes.len() && bytes[cursor] == b'}'
}

/// Flag a Go `if err != nil { }` whose body is empty: the error is checked, then discarded.
fn go_swallows(content: &str) -> Vec<RawFinding> {
    let bytes = content.as_bytes();
    let mut findings = Vec::new();
    let mut search_from = 0;
    // Scan each `!= nil` that is the condition of an `if` opening an empty block.
    while let Some(relative) = content[search_from..].find("!= nil") {
        let index = search_from + relative;
        let after = index + "!= nil".len();
        if on_if_line(content, index) && empty_block_at(content, bytes, after) {
            let line = content[..index].bytes().filter(|&byte| byte == b'\n').count() + 1;
            findings.push(RawFinding {
                rule_id: "swallowed_errors",
                line: Some(line),
                message: "empty error check swallows the error".to_string(),
            });
        }
        search_from = after;
    }
    findings
}

/// Whether an empty block (`{ }`) opens right after `pos`, separated only by whitespace.
///
/// Requiring only whitespace before the brace keeps a compound condition like `if err != nil && x`
/// from matching - only a bare `if err != nil { }` is flagged.
fn empty_block_at(content: &str, bytes: &[u8], pos: usize) -> bool {
    let brace = match content[pos..].find('{') {
        Some(relative) => pos + relative,
        None => return false,
    };
    if !content[pos..brace].trim().is_empty() {
        return false;
    }
    brace_body_is_empty(bytes, brace)
}

/// Whether the `!= nil` at `index` sits on a line whose statement is an `if`.
fn on_if_line(content: &str, index: usize) -> bool {
    let line_start = content[..index].rfind('\n').map(|newline| newline + 1).unwrap_or(0);
    content[line_start..index].trim_start().starts_with("if ")
}

/// Whether `byte` is part of an identifier (so `catch` inside one is not the keyword).
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_python_except_pass() {
        // A bare except that only passes is a swallow.
        let content = "try:\n    work()\nexcept Exception:\n    pass\n";
        let findings = check(content, Some(Language::Python));
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn flags_go_empty_err_check() {
        // An `if err != nil { }` with an empty body swallows the error.
        let swallow = check("func f() {\n    if err != nil {\n    }\n}\n", Some(Language::Go));
        assert_eq!(swallow.len(), 1);
        // A handled error (non-empty body) is fine.
        let handled = check("func f() {\n    if err != nil {\n        return err\n    }\n}\n", Some(Language::Go));
        assert!(handled.is_empty());
        // A compound condition is not the bare pattern, so it is left alone (high precision).
        let compound = check("func f() {\n    if err != nil && retry {\n    }\n}\n", Some(Language::Go));
        assert!(compound.is_empty());
    }

    #[test]
    fn flags_empty_typescript_catch() {
        // An empty catch block swallows the error.
        let findings = check("try { work(); } catch (e) {}\n", Some(Language::TypeScript));
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn passes_a_handled_catch() {
        // A catch that does something is not flagged.
        let findings = check("try { work(); } catch (e) { log(e); }\n", Some(Language::TypeScript));
        assert!(findings.is_empty());
    }

    #[test]
    fn ignores_catch_in_identifier() {
        // The substring `catch` inside an identifier is not the keyword.
        let findings = check("const catcher = {};\n", Some(Language::TypeScript));
        assert!(findings.is_empty());
    }
}
