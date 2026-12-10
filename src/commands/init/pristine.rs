//! Fingerprints of every template version the harness has shipped, to tell an untouched copy
//! from a customized one.
//!
//! `init` upgrades a file only when its content matches a version the harness itself once
//! wrote; anything else was edited by the project and is kept. The history is maintained by
//! the test below: changing a template fails it until the new fingerprint is appended, so the
//! list always covers what earlier releases installed. Never remove or replace an entry.

/// The FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// The FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// Carriage return, dropped before hashing so a CRLF checkout of a template still matches.
const CARRIAGE_RETURN: u8 = b'\r';

/// Fingerprint file content, ignoring carriage returns.
pub fn fingerprint(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .filter(|byte| **byte != CARRIAGE_RETURN)
        .fold(FNV_OFFSET, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME))
}

/// Whether `existing` is byte-for-byte (modulo line endings) a version the harness shipped at
/// `relative`, and so is safe to replace with the current template.
pub fn is_shipped_version(relative: &str, existing: &[u8]) -> bool {
    history(relative).contains(&fingerprint(existing))
}

/// Whether the harness tracks versions of the template at `relative`; an untracked template
/// holds project data and is only ever written when absent.
pub fn is_tracked(relative: &str) -> bool {
    !history(relative).is_empty()
}

/// Every fingerprint the template at `relative` has shipped with, oldest first.
fn history(relative: &str) -> &'static [u64] {
    match relative {
        "harness.config.toml" => &[
            230717792151197699, 371079270662058999, 1013835545240080825,
            17473111382902735764, 3956492461102179771, 10028975707966786321,
            6725935678626738121, 16998889126959423877, 1733396216042246946,
            15270519027031683076, 15995265602298864425, 4417792834514329889,
            6798293367085532492, 9502748120717566026, 2121760415635204982,
        ],
        "rules/rules.toml" => &[
            9196068304841644877, 14306509512424652800, 4226952136046256942,
            14305226274593630470, 8166543664628506960, 17935268996434974869,
            4113147720270598875,
        ],
        "rules/verify_dimensions.toml" => &[
            8864882852559486135, 7072233878649606838, 1859469420773124189,
            6028827797340355460,
        ],
        "ai_workspace/README.md" => &[
            15416252187586762121,
        ],
        "ai_workspace/adr/0000-template.md" => &[
            17993003141590442147,
        ],
        "ai_workspace/briefs/_template.md" => &[
            13838452404017799996,
        ],
        "docs/glossary/README.md" => &[
            15104522817488812682,
        ],
        "reviewer/REVIEW.md" => &[
            11680979610725144831,
        ],
        ".claude/skills/swe-verify/SKILL.md" => &[
            9007358349800511432, 4723971518100339764, 3213825916738448182,
            5163436966270218719, 18311558241797549253, 595965938358233663,
            17793919930880408620, 6215391986102145746,
        ],
        ".claude/agents/harness-reviewer.md" => &[
            4391643751262775160, 17168791731802050225,
        ],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The seed registry is project data from the first write, so it has no tracked history.
    const PROJECT_DATA: &str = "ai_workspace/registry/concepts.toml";

    #[test]
    fn every_current_template_is_in_its_history() {
        for (relative, content) in super::super::TEMPLATES {
            if *relative == PROJECT_DATA {
                assert!(!is_tracked(relative));
                continue;
            }
            assert!(
                is_shipped_version(relative, content.as_bytes()),
                "{relative} changed: append {} to its history in pristine.rs",
                fingerprint(content.as_bytes())
            );
        }
    }

    #[test]
    fn line_endings_do_not_change_the_fingerprint_but_edits_do() {
        assert_eq!(fingerprint(b"a\r\nb\n"), fingerprint(b"a\nb\n"));
        assert_ne!(fingerprint(b"a\nb\n"), fingerprint(b"a\nc\n"));
        assert!(!is_shipped_version("rules/rules.toml", b"edited by the project"));
    }
}
