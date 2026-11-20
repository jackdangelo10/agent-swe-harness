//! A small, dependency-free glob matcher for path patterns.
//!
//! Supports `?` (one character), `*` (any run within a path segment), and `**` (zero or more
//! whole segments). Patterns and paths are split on `/`, so `*` never crosses a `/` while
//! `**` spans directories. Used to let a repo say, in config, which files count as code and
//! which to exclude.

/// Whether `path` matches the glob `pattern` (both forward-slash separated).
pub fn matches(pattern: &str, path: &str) -> bool {
    let pattern_segments: Vec<&str> = pattern.split('/').collect();
    let path_segments: Vec<&str> = path.split('/').collect();
    match_segments(&pattern_segments, &path_segments)
}

/// Match pattern segments against path segments, with `**` spanning zero or more segments.
fn match_segments(pattern: &[&str], path: &[&str]) -> bool {
    // An empty pattern matches only an empty path.
    let first = match pattern.first() {
        Some(first) => *first,
        None => return path.is_empty(),
    };
    if first == "**" {
        // `**` consumes zero or more path segments; try each split point.
        for taken in 0..=path.len() {
            if match_segments(&pattern[1..], &path[taken..]) {
                return true;
            }
        }
        return false;
    }
    // A literal segment needs a path segment to match against.
    match path.split_first() {
        Some((segment, rest)) if match_segment(first, segment) => match_segments(&pattern[1..], rest),
        _ => false,
    }
}

/// Match a single pattern segment against a path segment, with `*` and `?`.
fn match_segment(pattern: &str, segment: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let segment: Vec<char> = segment.chars().collect();
    match_chars(&pattern, &segment)
}

/// Match pattern characters against segment characters, with `*` (any run) and `?` (one).
fn match_chars(pattern: &[char], text: &[char]) -> bool {
    match pattern.split_first() {
        // An empty pattern matches only empty text.
        None => text.is_empty(),
        Some(('*', rest)) => {
            // `*` matches any number of characters within the segment.
            (0..=text.len()).any(|skip| match_chars(rest, &text[skip..]))
        }
        Some(('?', rest)) => !text.is_empty() && match_chars(rest, &text[1..]),
        Some((literal, rest)) => {
            matches!(text.split_first(), Some((head, tail)) if head == literal && match_chars(rest, tail))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `*` matches within a segment but never crosses a slash.
    #[test]
    fn star_stays_within_a_segment() {
        assert!(matches("*.rs", "foo.rs"));
        assert!(!matches("*.rs", "src/foo.rs"));
        assert!(matches("src/*.rs", "src/foo.rs"));
        assert!(!matches("src/*.rs", "src/a/foo.rs"));
    }

    /// `**` spans zero or more directory segments.
    #[test]
    fn double_star_spans_segments() {
        assert!(matches("src/**", "src/a/b.rs"));
        assert!(matches("src/**", "src"));
        assert!(matches("**/*.gen.ts", "a/b/foo.gen.ts"));
        assert!(matches("**/*.gen.ts", "foo.gen.ts"));
        assert!(matches("**", "anything/at/all.rs"));
    }

    /// `?` matches exactly one character.
    #[test]
    fn question_matches_one_char() {
        assert!(matches("a?c", "abc"));
        assert!(!matches("a?c", "ac"));
        assert!(!matches("a?c", "abbc"));
    }

    /// A pattern that does not match returns false.
    #[test]
    fn non_matches() {
        assert!(!matches("src/**/*.ts", "src/foo.rs"));
        assert!(!matches("test/**", "src/a.rs"));
    }
}
