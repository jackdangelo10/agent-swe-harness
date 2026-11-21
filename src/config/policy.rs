//! Repo-level hygiene policies expressed in config: secret patterns and test layout. Each has a
//! tier and sensible defaults, and is consumed by the matching whole-repo / per-file check.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::rules::Tier;

/// Secret-hygiene policy: patterns that must be covered by .gitignore and never git-tracked.
#[derive(Debug, Deserialize)]
pub struct SecretsConfig {
    /// The tier of a hygiene violation: block (default), flag, or off.
    #[serde(default = "default_secrets_tier")]
    pub tier: Tier,
    /// Sensitive filename patterns (globs) that must be gitignored and must not be tracked.
    #[serde(default = "default_secret_patterns")]
    pub patterns: Vec<String>,
    /// Patterns exempt from the tracked-file check (for example committed .env.example files).
    #[serde(default = "default_secret_allow")]
    pub allow: Vec<String>,
}

impl Default for SecretsConfig {
    /// The default policy: block, with the common secret patterns and example-file exemptions.
    fn default() -> Self {
        Self { tier: default_secrets_tier(), patterns: default_secret_patterns(), allow: default_secret_allow() }
    }
}

/// The default tier for secret-hygiene violations: block.
fn default_secrets_tier() -> Tier {
    Tier::Block
}

/// The default sensitive patterns: the .env family, common private keys, and credential files.
fn default_secret_patterns() -> Vec<String> {
    [
        ".env", ".env.*", "*.pem", "*.key", "*.p12", "*.pfx", "*.p8", "*.keystore", "*.jks",
        "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "credentials.json", "*.pkcs12",
    ]
    .iter()
    .map(|pattern| pattern.to_string())
    .collect()
}

/// The default tracked-check exemptions: example and template env files.
fn default_secret_allow() -> Vec<String> {
    [".env.example", ".env.sample", ".env.template", ".env.dist"].iter().map(|pattern| pattern.to_string()).collect()
}

/// Test-layout policy, per language: a file matching a language's test markers must live in one
/// of that language's locations. Each language falls back to its built-in convention (`policy_for`).
#[derive(Debug, Deserialize)]
pub struct TestsConfig {
    /// The tier of a misplaced-test violation: flag (default), block, or off.
    #[serde(default = "default_tests_tier")]
    pub tier: Tier,
    /// Per-language policy overrides, keyed by language name (`[tests.python]`, `[tests.gdscript]`,
    /// ...). A language with no override falls back to its built-in convention via `policy_for`.
    #[serde(flatten, default)]
    pub languages: BTreeMap<String, LanguagePolicy>,
}

/// One language's test-layout convention: what marks a file a test, and where such files may live.
#[derive(Debug, Clone, Deserialize)]
pub struct LanguagePolicy {
    /// Filename globs that mark a file as a test for this language.
    #[serde(default)]
    pub markers: Vec<String>,
    /// Path globs where this language's test files are allowed to live.
    #[serde(default)]
    pub locations: Vec<String>,
}

impl Default for TestsConfig {
    /// The default policy: flag tier, with no overrides (each language uses its built-in default).
    fn default() -> Self {
        Self { tier: default_tests_tier(), languages: BTreeMap::new() }
    }
}

impl TestsConfig {
    /// The effective policy for a language: a configured override, else the built-in convention.
    pub fn policy_for(&self, language: &str) -> Option<LanguagePolicy> {
        self.languages.get(language).cloned().or_else(|| default_test_policy(language))
    }
}

/// The default tier for a misplaced test: flag (a soft nudge, justifiable per file).
fn default_tests_tier() -> Tier {
    Tier::Flag
}

/// The built-in test-layout convention for a language, or `None` when its convention is to
/// colocate tests with source (Rust `#[cfg(test)]`, Go `_test.go`, TS/JS `.test`), which is not
/// policed. Python and GDScript conventionally keep tests in a directory, so they are nudged there.
fn default_test_policy(language: &str) -> Option<LanguagePolicy> {
    let policy = |markers: &[&str], locations: &[&str]| LanguagePolicy {
        markers: markers.iter().map(|glob| glob.to_string()).collect(),
        locations: locations.iter().map(|glob| glob.to_string()).collect(),
    };
    match language {
        "python" => Some(policy(&["test_*.py", "*_test.py"], &["tests/**", "**/tests/**", "e2e/**"])),
        "gdscript" => Some(policy(&["test_*.gd", "*_test.gd"], &["test/**", "tests/**", "**/test/**", "**/tests/**"])),
        _ => None,
    }
}
