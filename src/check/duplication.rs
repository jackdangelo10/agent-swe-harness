//! Check: flag duplicated logic across the codebase (the law of 3).
//!
//! Detects blocks of logic that recur three or more times, the point at which a shared
//! abstraction is usually warranted. It works on normalized "logical lines" (blank and
//! comment-only lines stripped, internal whitespace collapsed) so cosmetic spacing does not
//! hide a duplicate and differing comments do not manufacture a false one. It compares exact
//! token content and does not normalize identifiers, so it reports real copy-paste rather
//! than mere structural rhyme. Being flag-tier, it nudges toward extraction; it never blocks.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::check::{Located, RawFinding};
use crate::config::HarnessConfig;
use crate::source::SourceFile;

/// Default minimum token span for a duplicated block to be worth reporting.
const DEFAULT_MIN_TOKENS: usize = 50;

/// Number of consecutive logical lines compared as one window.
const WINDOW: usize = 5;

/// How many times a block must occur before it is flagged (the law of 3).
const MIN_OCCURRENCES: usize = 3;

/// A source line reduced to its significant content, with provenance.
struct LogicalLine {
    /// The 1-based source line this came from.
    line: usize,
    /// The normalized text: trimmed, with internal whitespace collapsed.
    text: String,
    /// The number of tokens in the text.
    tokens: usize,
}

/// Flag blocks of logic that recur at least `MIN_OCCURRENCES` times across `files`.
pub fn check(files: &[SourceFile], config: &HarnessConfig) -> Vec<Located> {
    // Resolve the significance threshold from config, falling back to the default.
    let min_tokens = config
        .rule("duplication")
        .and_then(|settings| settings.min_tokens)
        .unwrap_or(DEFAULT_MIN_TOKENS);

    // Reduce every file to its logical lines once.
    let per_file: Vec<Vec<LogicalLine>> = files.iter().map(logical_lines).collect();

    // Group window fingerprints to the (file, start) positions that produced them.
    let groups = fingerprint_windows(&per_file, min_tokens);

    // Mark the logical lines covered by any window that recurs often enough.
    let covered = match cover_duplicated(&per_file, &groups) {
        Some(covered) => covered,
        None => return Vec::new(),
    };

    // Merge contiguous covered lines per file into one finding per duplicated region.
    report_runs(files, &per_file, &covered)
}

/// Reduce a file to its logical lines, dropping blank and comment-only lines.
///
/// Files in a language the harness does not model yield nothing, since their comment syntax
/// is unknown and stripping would be unreliable.
fn logical_lines(file: &SourceFile) -> Vec<LogicalLine> {
    // Without known comment syntax, the file is not analyzed for duplication.
    let prefixes = match file.language {
        Some(language) => language.comment_prefixes(),
        None => return Vec::new(),
    };
    let mut lines = Vec::new();
    for (index, raw) in file.content.lines().enumerate() {
        let trimmed = raw.trim();
        // Drop blank lines and lines that are only a comment.
        if trimmed.is_empty() || prefixes.iter().any(|prefix| trimmed.starts_with(prefix)) {
            continue;
        }
        let text = normalize(trimmed);
        let tokens = count_tokens(&text);
        lines.push(LogicalLine { line: index + 1, text, tokens });
    }
    lines
}

/// Fingerprint every significant window and index the positions that produced each one.
fn fingerprint_windows(
    per_file: &[Vec<LogicalLine>],
    min_tokens: usize,
) -> HashMap<u64, Vec<(usize, usize)>> {
    let mut groups: HashMap<u64, Vec<(usize, usize)>> = HashMap::new();
    for (file_index, lines) in per_file.iter().enumerate() {
        // A file shorter than the window contributes no comparisons.
        if lines.len() < WINDOW {
            continue;
        }
        for start in 0..=(lines.len() - WINDOW) {
            let window = &lines[start..start + WINDOW];
            // Only windows spanning enough tokens are significant enough to flag.
            let tokens: usize = window.iter().map(|line| line.tokens).sum();
            if tokens < min_tokens {
                continue;
            }
            groups.entry(fingerprint(window)).or_default().push((file_index, start));
        }
    }
    groups
}

/// Mark the logical lines covered by any window recurring at least `MIN_OCCURRENCES` times.
///
/// Returns `None` when nothing recurs often enough, so the caller can exit early.
fn cover_duplicated(
    per_file: &[Vec<LogicalLine>],
    groups: &HashMap<u64, Vec<(usize, usize)>>,
) -> Option<Vec<Vec<bool>>> {
    let mut covered: Vec<Vec<bool>> = per_file.iter().map(|lines| vec![false; lines.len()]).collect();
    let mut any = false;
    for positions in groups.values() {
        // The law of 3: fewer than three occurrences is not yet a duplication.
        if positions.len() < MIN_OCCURRENCES {
            continue;
        }
        any = true;
        // Mark every line each occurrence of this block spans.
        for &(file_index, start) in positions {
            for offset in 0..WINDOW {
                covered[file_index][start + offset] = true;
            }
        }
    }
    if any {
        Some(covered)
    } else {
        None
    }
}

/// Merge contiguous covered lines in each file into one finding per duplicated region.
fn report_runs(
    files: &[SourceFile],
    per_file: &[Vec<LogicalLine>],
    covered: &[Vec<bool>],
) -> Vec<Located> {
    let mut located = Vec::new();
    for (file_index, flags) in covered.iter().enumerate() {
        let lines = &per_file[file_index];
        let mut index = 0;
        while index < flags.len() {
            // Skip past uncovered lines.
            if !flags[index] {
                index += 1;
                continue;
            }
            // Extend over the contiguous covered run.
            let run_start = index;
            while index < flags.len() && flags[index] {
                index += 1;
            }
            let start_line = lines[run_start].line;
            let end_line = lines[index - 1].line;
            located.push(Located {
                path: files[file_index].path.clone(),
                finding: RawFinding {
                    rule_id: "duplication",
                    line: Some(start_line),
                    message: format!(
                        "lines {start_line}-{end_line} duplicate logic that recurs at least \
                         {MIN_OCCURRENCES} times; extract a shared abstraction (law of 3)"
                    ),
                },
            });
        }
    }
    located
}

/// Collapse a line's internal whitespace so spacing differences do not hide a duplicate.
fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Count tokens in a normalized line: each identifier/number run and each symbol is one.
fn count_tokens(text: &str) -> usize {
    let mut count = 0;
    let mut in_word = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            // A new identifier or number run begins one token.
            if !in_word {
                count += 1;
                in_word = true;
            }
        } else {
            in_word = false;
            // Each non-whitespace symbol is its own token.
            if !ch.is_whitespace() {
                count += 1;
            }
        }
    }
    count
}

/// Hash a window of logical lines into a fingerprint for grouping within this run.
fn fingerprint(window: &[LogicalLine]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for line in window {
        line.text.hash(&mut hasher);
        // A separator byte keeps line boundaries from colliding across windows.
        0u8.hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Language;
    use std::path::PathBuf;

    /// Build a Rust source fixture at `path` with the given content.
    fn file(path: &str, content: &str) -> SourceFile {
        SourceFile {
            path: PathBuf::from(path),
            content: content.to_string(),
            language: Some(Language::Rust),
        }
    }

    /// A distinctive five-line block that clears the token threshold.
    fn block(tag: &str) -> String {
        format!(
            "let total = compute_total(items, {tag}, weights);\n\
             let scaled = total * factor + offset - adjustment;\n\
             let clamped = scaled.max(lower_bound).min(upper_bound);\n\
             let rounded = (clamped * scale).round() / scale;\n\
             results.insert(key.clone(), rounded + baseline);\n"
        )
    }

    /// The same block in three files is flagged on each occurrence (law of 3).
    #[test]
    fn flags_a_block_repeated_three_times() {
        // The same block in three files is a law-of-3 duplication.
        let body = block("mode");
        let files = vec![
            file("a.rs", &format!("//! a\nfn a() {{\n{body}}}\n")),
            file("b.rs", &format!("//! b\nfn b() {{\n{body}}}\n")),
            file("c.rs", &format!("//! c\nfn c() {{\n{body}}}\n")),
        ];
        let findings = check(&files, &HarnessConfig::default());
        assert_eq!(findings.len(), 3, "each occurrence is reported once");
    }

    /// Two occurrences are under the law-of-3 threshold and are not flagged.
    #[test]
    fn ignores_a_block_repeated_only_twice() {
        // Two occurrences are under the law-of-3 threshold.
        let body = block("mode");
        let files = vec![
            file("a.rs", &format!("//! a\nfn a() {{\n{body}}}\n")),
            file("b.rs", &format!("//! b\nfn b() {{\n{body}}}\n")),
        ];
        assert!(check(&files, &HarnessConfig::default()).is_empty());
    }

    /// A trivial one-line repeat does not span enough tokens to be flagged.
    #[test]
    fn ignores_short_blocks_under_the_token_threshold() {
        // A trivial one-line repeat does not span enough tokens to matter.
        let files = vec![
            file("a.rs", "//! a\nlet x = 1;\n"),
            file("b.rs", "//! b\nlet x = 1;\n"),
            file("c.rs", "//! c\nlet x = 1;\n"),
        ];
        assert!(check(&files, &HarnessConfig::default()).is_empty());
    }

    /// Normalization collapses whitespace; token counting sums identifiers and symbols.
    #[test]
    fn tokenizes_and_normalizes() {
        // Runs of whitespace collapse to a single space.
        assert_eq!(normalize("  a   b\tc "), "a b c");
        // `a + b` is three tokens: a, +, b.
        assert_eq!(count_tokens("a + b"), 3);
        // `foo(bar, baz)` is six: foo ( bar , baz ).
        assert_eq!(count_tokens("foo(bar, baz)"), 6);
    }
}
