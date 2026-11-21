//! Check: flag files longer than the configured line limit.

use crate::check::RawFinding;
use crate::config::HarnessConfig;

/// Default maximum lines before a file should be reconsidered for splitting.
const DEFAULT_MAX_LINES: usize = 500;

/// Flag `content` when its line count exceeds the configured maximum.
pub fn check(content: &str, config: &HarnessConfig) -> Vec<RawFinding> {
    // Resolve the limit from config, falling back to the default.
    let max = config
        .rule("file_length")
        .and_then(|settings| settings.max_lines)
        .unwrap_or(DEFAULT_MAX_LINES);
    // Count lines and compare against the limit.
    let count = content.lines().count();
    if count > max {
        vec![RawFinding {
            rule_id: "file_length",
            line: None,
            message: format!(
                "file has {count} lines, over the limit of {max}; consider splitting by feature"
            ),
        }]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_a_file_over_the_limit() {
        // A file of 501 lines exceeds the default limit of 500.
        let content = "x\n".repeat(501);
        let findings = check(&content, &HarnessConfig::default());
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn passes_a_short_file() {
        // A small file is under the limit.
        assert!(check("a\nb\nc\n", &HarnessConfig::default()).is_empty());
    }
}
