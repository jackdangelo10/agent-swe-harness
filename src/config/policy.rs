//! Repo-level hygiene policies expressed in config: secret patterns and test layout. Each has a
//! tier and sensible defaults, and is consumed by the matching whole-repo / per-file check.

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

/// Test-layout policy: a file whose name marks it a test must live in an allowed location.
#[derive(Debug, Deserialize)]
pub struct TestsConfig {
    /// The tier of a misplaced-test violation: flag (default), block, or off.
    #[serde(default = "default_tests_tier")]
    pub tier: Tier,
    /// Filename globs that mark a file as a test (so it is subject to the layout policy).
    #[serde(default = "default_test_markers")]
    pub markers: Vec<String>,
    /// Path globs where test files are allowed to live (unit, integration, e2e locations).
    #[serde(default = "default_test_locations")]
    pub locations: Vec<String>,
}

impl Default for TestsConfig {
    /// The default policy: flag, with common separate-file test markers and test-dir locations.
    fn default() -> Self {
        Self { tier: default_tests_tier(), markers: default_test_markers(), locations: default_test_locations() }
    }
}

/// The default tier for a misplaced test: flag (a soft nudge, justifiable per file).
fn default_tests_tier() -> Tier {
    Tier::Flag
}

/// The default test-file markers: the common Python and TypeScript separate-file conventions.
fn default_test_markers() -> Vec<String> {
    ["test_*.py", "*_test.py", "*.test.ts", "*.spec.ts"].iter().map(|glob| glob.to_string()).collect()
}

/// The default allowed test locations: the conventional unit/integration/e2e directories.
fn default_test_locations() -> Vec<String> {
    ["tests/**", "test/**", "**/tests/**", "**/__tests__/**", "e2e/**", "spec/**", "**/spec/**"]
        .iter()
        .map(|glob| glob.to_string())
        .collect()
}
