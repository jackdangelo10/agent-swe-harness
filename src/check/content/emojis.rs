//! Check: no emoji or decorative pictographic characters in source.

use crate::check::RawFinding;

/// Scan `content` for emoji characters, reporting the first on each offending line.
pub fn check(content: &str) -> Vec<RawFinding> {
    let mut findings = Vec::new();
    // Inspect each line, flagging the first pictographic character it contains.
    for (index, line) in content.lines().enumerate() {
        if let Some(character) = line.chars().find(|&c| is_emoji(c)) {
            findings.push(RawFinding {
                rule_id: "emojis_in_code",
                line: Some(index + 1),
                message: format!("emoji or pictographic character '{character}' is not allowed"),
            });
        }
    }
    findings
}

/// Whether `character` falls in a Unicode range used for emoji and decorative pictographs.
///
/// Deliberately conservative: arrows and common typographic symbols are excluded so that
/// ordinary prose in comments does not trip the check.
fn is_emoji(character: char) -> bool {
    let code = character as u32;
    matches!(code,
        0x1F000..=0x1FAFF   // pictographs, emoticons, transport, flags, supplemental, extended-A
        | 0x2600..=0x27BF   // miscellaneous symbols and dingbats
        | 0xFE00..=0xFE0F   // variation selectors
        | 0x200D            // zero-width joiner used in emoji sequences
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_a_line_with_an_emoji() {
        // Build the emoji from its code point so this source file stays emoji-free.
        let party = '\u{1F389}';
        let content = format!("// done {party}\nlet x = 1;\n");
        let findings = check(&content);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].line, Some(1));
    }

    #[test]
    fn passes_plain_source() {
        // Ordinary ASCII source produces no findings.
        assert!(check("fn main() {}\n").is_empty());
    }

    #[test]
    fn does_not_flag_an_arrow() {
        // A right-arrow in prose is not treated as an emoji.
        assert!(check("// maps x -> y via \u{2192}\n").is_empty());
    }
}
