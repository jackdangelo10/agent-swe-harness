//! Verification-swarm settings: how `verify run` sizes the fan-out and picks per-dimension models.
//!
//! Parses the `[verify]` and `[verify.models]` blocks of `harness.config.toml`. The thresholds
//! mirror the swe-verify skill; `models` overrides a dimension's canonical default from
//! `rules/verify_dimensions.toml`. Every field has a default, so the block may be omitted entirely.

use std::collections::BTreeMap;

use serde::Deserialize;

/// Verification-swarm settings for `verify run`.
#[derive(Debug, Deserialize)]
pub struct VerifyConfig {
    /// Hard cap on verification agents for one change.
    #[serde(default = "default_max_agents")]
    pub max_agents: usize,
    /// Most agents running at once, to keep per-review cost predictable.
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    /// One-pass model for small changes; explicit project setting, independent of dimension defaults.
    #[serde(default = "default_small_model")]
    pub small_change_model: String,
    /// Maximum headless reviewer turns, including structured-output retries.
    #[serde(default = "default_max_turns")]
    pub max_turns: usize,
    /// API-dollar estimate bound per headless reviewer, not a subscription-quota percentage.
    #[serde(default = "default_max_budget")]
    pub max_budget_usd: f64,
    /// At or under both small thresholds, one agent judges every dimension.
    #[serde(default = "default_small_files")]
    pub small_change_files: usize,
    /// The line half of the small-change threshold.
    #[serde(default = "default_small_lines")]
    pub small_change_lines: usize,
    /// Over either large threshold (or a new subsystem), the full per-principle fan-out.
    #[serde(default = "default_large_files")]
    pub large_change_files: usize,
    /// The line half of the large-change threshold.
    #[serde(default = "default_large_lines")]
    pub large_change_lines: usize,
    /// Skip the dimensions the deterministic checker already proves when it passes clean.
    #[serde(default = "default_true")]
    pub skip_deterministically_confirmed: bool,
    /// Per-dimension model override (`[verify.models]`); an unlisted dimension uses its default.
    #[serde(default)]
    pub models: BTreeMap<String, String>,
}

impl Default for VerifyConfig {
    /// The defaults that match the swe-verify skill and `harness.config.toml`.
    fn default() -> Self {
        Self {
            max_agents: default_max_agents(),
            concurrency: default_concurrency(),
            small_change_model: default_small_model(),
            max_turns: default_max_turns(),
            max_budget_usd: default_max_budget(),
            small_change_files: default_small_files(),
            small_change_lines: default_small_lines(),
            large_change_files: default_large_files(),
            large_change_lines: default_large_lines(),
            skip_deterministically_confirmed: true,
            models: BTreeMap::new(),
        }
    }
}

/// The default hard cap on verification agents for one change.
fn default_max_agents() -> usize {
    3
}

/// The default number of verification agents running at once.
fn default_concurrency() -> usize {
    2
}

/// The default file count at or under which a change is small.
fn default_small_files() -> usize {
    2
}

/// The default line count at or under which a change is small.
fn default_small_lines() -> usize {
    40
}

/// The default file count over which a change is large.
fn default_large_files() -> usize {
    8
}

/// The default line count over which a change is large.
fn default_large_lines() -> usize {
    400
}

/// The default for a boolean setting that is on unless configured off.
fn default_true() -> bool {
    true
}

/// Routine model for a small review; difficult findings can request a separate reasoning review.
fn default_small_model() -> String {
    "sonnet".to_string()
}

/// Two turns permit a structured-output response without an open-ended review loop.
fn default_max_turns() -> usize {
    2
}

/// Half a dollar in API-equivalent accounting per headless review.
fn default_max_budget() -> f64 {
    0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An omitted `[verify]` block yields the skill-matching defaults.
    #[test]
    fn defaults_match_the_skill() {
        let config = VerifyConfig::default();
        assert_eq!(config.max_agents, 3);
        assert_eq!(config.concurrency, 2);
        assert_eq!(config.small_change_files, 2);
        assert_eq!(config.large_change_lines, 400);
        assert!(config.skip_deterministically_confirmed);
        assert!(config.models.is_empty());
    }

    /// A partial block keeps defaults for the unspecified fields and reads the model overrides.
    #[test]
    fn partial_block_fills_defaults_and_reads_models() {
        let toml = "concurrency = 2\n[models]\nabstraction = \"opus\"\n";
        let config: VerifyConfig = toml::from_str(toml).expect("parse");
        assert_eq!(config.concurrency, 2);
        assert_eq!(config.max_agents, 3);
        assert_eq!(config.models.get("abstraction").map(String::as_str), Some("opus"));
    }
}
