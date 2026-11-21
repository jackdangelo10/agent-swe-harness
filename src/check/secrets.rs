//! Secret hygiene: sensitive filename patterns must be covered by .gitignore, and no git-tracked
//! file may match one. Catches the classic leak - a committed .env or private key, or a secret
//! pattern that was never ignored in the first place.

use crate::check::Finding;
use crate::config::{HarnessConfig, SecretsConfig};
use crate::rules::Tier;

/// The rule id reported for every secret-hygiene finding.
const RULE_ID: &str = "secrets";

/// Check secret hygiene: required patterns are gitignored, and no tracked file matches one.
///
/// Returns a finding per uncovered pattern and per tracked secret, at the policy's tier. A repo
/// may disable the check with `tier = "off"`.
pub fn secrets_check(config: &HarnessConfig) -> Vec<Finding> {
    let policy = &config.secrets;
    if policy.tier == Tier::Off {
        return Vec::new();
    }
    let mut findings = Vec::new();
    gitignore_gaps(&mut findings, config, policy);
    tracked_secrets(&mut findings, config, policy);
    findings
}

/// Flag each sensitive pattern that .gitignore does not cover.
fn gitignore_gaps(out: &mut Vec<Finding>, config: &HarnessConfig, policy: &SecretsConfig) {
    let path = config.base_dir.join(".gitignore");
    // A missing .gitignore means nothing is covered; read it as empty so every pattern flags.
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    let globs = parse_gitignore(&content);
    for pattern in &policy.patterns {
        if !covered(pattern, &globs) {
            let message = format!("sensitive pattern {pattern:?} is not covered by .gitignore");
            out.push(finding(policy.tier, message, ".gitignore".to_string()));
        }
    }
}

/// Flag each git-tracked file whose name matches a sensitive pattern (a committed secret).
///
/// Uses `git ls-files`. When git is unavailable the check is skipped with a note rather than
/// failing: no git means no tracked files, and a false block offline is worse than a miss.
fn tracked_secrets(out: &mut Vec<Finding>, config: &HarnessConfig, policy: &SecretsConfig) {
    let mut command = std::process::Command::new("git");
    command.args(["ls-files"]);
    // Anchor at the worktree root, so a run from a subdirectory still lists the whole repo,
    // matching where gitignore_gaps reads .gitignore. Empty base_dir means use the cwd.
    if !config.base_dir.as_os_str().is_empty() {
        command.current_dir(&config.base_dir);
    }
    let output = match command.output() {
        Ok(output) if output.status.success() => output,
        Ok(_) | Err(_) => {
            eprintln!("swe-harness: could not list tracked files (git unavailable); skipping tracked-secret check");
            return;
        }
    };
    let listing = String::from_utf8_lossy(&output.stdout);
    for tracked in listing.lines() {
        let name = basename(tracked);
        if is_secret_file(name, &policy.patterns, &policy.allow) {
            let message = format!("tracked file {tracked:?} matches a sensitive pattern; it should not be committed");
            out.push(finding(policy.tier, message, tracked.to_string()));
        }
    }
}

/// Whether a filename is a secret: it matches a sensitive pattern and no `allow` exemption.
fn is_secret_file(name: &str, patterns: &[String], allow: &[String]) -> bool {
    let matches_any = |globs: &[String]| globs.iter().any(|glob| crate::glob::matches(glob, name));
    matches_any(patterns) && !matches_any(allow)
}

/// Whether any .gitignore glob covers a sensitive pattern, tested via a representative filename.
fn covered(pattern: &str, globs: &[String]) -> bool {
    let repr = representative(pattern);
    globs.iter().any(|glob| crate::glob::matches(glob, &repr) || crate::glob::matches(glob, basename(&repr)))
}

/// A concrete representative filename for a glob pattern, with wildcards filled by `x`.
///
/// So `*.pem` becomes `x.pem` and `.env.*` becomes `.env.x`, giving .gitignore globs something
/// concrete to match against.
fn representative(pattern: &str) -> String {
    pattern.chars().map(|character| if character == '*' || character == '?' { 'x' } else { character }).collect()
}

/// Parse .gitignore into match globs: drop comments and negations, strip leading/trailing slashes.
fn parse_gitignore(content: &str) -> Vec<String> {
    content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with('!'))
        .map(|line| line.trim_start_matches('/').trim_end_matches('/').to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

/// The final path segment of a forward-slash path.
fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Build a secret-hygiene finding at the policy's tier.
fn finding(tier: Tier, message: String, path: String) -> Finding {
    Finding {
        rule_id: RULE_ID.to_string(),
        tier: tier.label().to_string(),
        blocking: tier.is_blocking(),
        path,
        line: None,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Representative filenames fill wildcards so .gitignore globs have something to match.
    #[test]
    fn representative_fills_wildcards() {
        assert_eq!(representative("*.pem"), "x.pem");
        assert_eq!(representative(".env.*"), ".env.x");
        assert_eq!(representative(".env"), ".env");
    }

    /// A pattern is covered when a .gitignore glob matches its representative, else it is a gap.
    #[test]
    fn coverage_tracks_gitignore_globs() {
        let globs = parse_gitignore("# keys\n/.env\n*.pem\nbuild/\n");
        assert!(covered(".env", &globs));
        assert!(covered("*.pem", &globs));
        assert!(!covered("*.key", &globs));
    }

    /// A tracked file is a secret when it matches a pattern and no allow exemption.
    #[test]
    fn secret_file_detection_respects_allow() {
        let patterns = vec![".env".to_string(), ".env.*".to_string(), "*.pem".to_string()];
        let allow = vec![".env.example".to_string()];
        assert!(is_secret_file(".env", &patterns, &allow));
        assert!(is_secret_file("server.pem", &patterns, &allow));
        assert!(is_secret_file(".env.local", &patterns, &allow));
        // The example file is exempt, and ordinary source is never a secret.
        assert!(!is_secret_file(".env.example", &patterns, &allow));
        assert!(!is_secret_file("main.rs", &patterns, &allow));
    }

    /// gitignore_gaps flags a pattern the repo's .gitignore does not cover, and none when it does.
    #[test]
    fn gitignore_gaps_flag_uncovered_patterns() {
        let dir = std::env::temp_dir().join(format!("swe-secrets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join(".gitignore"), ".env\n").expect("write");
        let mut config = HarnessConfig { base_dir: dir.clone(), ..Default::default() };
        config.secrets.patterns = vec![".env".to_string(), "*.pem".to_string()];
        let mut findings = Vec::new();
        gitignore_gaps(&mut findings, &config, &config.secrets);
        // .env is covered; *.pem is not.
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("*.pem"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repo with no .gitignore at all flags every sensitive pattern as uncovered.
    #[test]
    fn missing_gitignore_flags_every_pattern() {
        let dir = std::env::temp_dir().join(format!("swe-secrets-none-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        // No .gitignore is written.
        let mut config = HarnessConfig { base_dir: dir.clone(), ..Default::default() };
        config.secrets.patterns = vec![".env".to_string(), "*.pem".to_string()];
        let mut findings = Vec::new();
        gitignore_gaps(&mut findings, &config, &config.secrets);
        assert_eq!(findings.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Path basenames are taken from the last segment.
    #[test]
    fn basename_takes_last_segment() {
        assert_eq!(basename("config/secret.pem"), "secret.pem");
        assert_eq!(basename(".env"), ".env");
    }
}
