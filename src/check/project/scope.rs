//! Line-scoping for banned patterns: match the whole line, only comments, only code, or only
//! the contents of string literals, per a rule's `where`.

use crate::config::WhereScope;
use crate::lang::Language;

/// The text regions of `line` a banned pattern should be matched against, per `scope`.
pub fn scoped_regions(line: &str, scope: WhereScope, language: Option<Language>) -> Vec<&str> {
    match scope {
        WhereScope::Line => vec![line],
        WhereScope::Comment => comment_part(line, language).into_iter().collect(),
        WhereScope::Code => vec![code_part(line, language)],
        WhereScope::String => string_regions(line),
    }
}

/// The comment portion of a line (from the line-comment marker on), if present.
fn comment_part(line: &str, language: Option<Language>) -> Option<&str> {
    line.find(line_comment_marker(language)).map(|position| &line[position..])
}

/// The code portion of a line (up to any line-comment marker).
fn code_part(line: &str, language: Option<Language>) -> &str {
    match line.find(line_comment_marker(language)) {
        Some(position) => &line[..position],
        None => line,
    }
}

/// The contents of quoted string literals on the line (single or double quotes).
fn string_regions(line: &str) -> Vec<&str> {
    let bytes = line.as_bytes();
    let mut regions = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let quote = bytes[index];
        if quote == b'"' || quote == b'\'' {
            // Take up to the matching closing quote, if the line has one.
            if let Some(end) = line[index + 1..].find(quote as char) {
                regions.push(&line[index + 1..index + 1 + end]);
                index = index + 1 + end + 1;
                continue;
            }
        }
        index += 1;
    }
    regions
}

/// The line-comment marker for a language (`#` for Python/GDScript, `//` otherwise).
fn line_comment_marker(language: Option<Language>) -> &'static str {
    match language {
        Some(Language::Python) | Some(Language::GdScript) => "#",
        _ => "//",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Line scope returns the whole line.
    #[test]
    fn line_scope_is_the_whole_line() {
        assert_eq!(scoped_regions("a = 1 # note", WhereScope::Line, Some(Language::Python)), vec!["a = 1 # note"]);
    }

    /// Comment and code scopes split at the line-comment marker.
    #[test]
    fn comment_and_code_split_at_the_marker() {
        let line = "print(x) # TODO later";
        assert_eq!(scoped_regions(line, WhereScope::Comment, Some(Language::GdScript)), vec!["# TODO later"]);
        assert_eq!(scoped_regions(line, WhereScope::Code, Some(Language::GdScript)), vec!["print(x) "]);
        // A line without a comment has no comment region.
        assert!(scoped_regions("print(x)", WhereScope::Comment, Some(Language::GdScript)).is_empty());
    }

    /// String scope returns the contents of quoted literals.
    #[test]
    fn string_scope_extracts_quoted_contents() {
        let line = r#"var s = "http://x" + 'y'"#;
        assert_eq!(scoped_regions(line, WhereScope::String, Some(Language::GdScript)), vec!["http://x", "y"]);
    }

    /// The comment marker is `//` for non-Python/GDScript languages.
    #[test]
    fn default_marker_is_slash_slash() {
        assert_eq!(scoped_regions("let x = 1; // TODO", WhereScope::Comment, Some(Language::Rust)), vec!["// TODO"]);
        assert_eq!(scoped_regions("let x = 1; // TODO", WhereScope::Code, Some(Language::Rust)), vec!["let x = 1; "]);
    }

    /// An unterminated quote yields no string region.
    #[test]
    fn unterminated_quote_yields_no_region() {
        assert!(scoped_regions("s = \"oops", WhereScope::String, Some(Language::Rust)).is_empty());
    }
}
