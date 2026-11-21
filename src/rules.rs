//! The canonical rule set: the `Rule` and `Tier` types and loading from `rules/rules.toml`.
//!
//! This is the single source of truth for rule text and default tiers. The
//! `compile` submodule renders it into the per-agent docs.

pub mod compile;

use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::config::HarnessConfig;

/// What a rule violation does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// Reject the edit or commit.
    Block,
    /// Warn and log; passes only with a recorded justification.
    Flag,
    /// No mechanical check; routed to the reviewer.
    Judgment,
    /// Pure guidance; never checked, never blocks.
    Advisory,
    /// Disabled for this project.
    Off,
}

impl Tier {
    /// Whether a finding at this tier should fail the check.
    pub fn is_blocking(self) -> bool {
        matches!(self, Tier::Block)
    }

    /// A short lowercase label for display and serialization.
    pub fn label(self) -> &'static str {
        match self {
            Tier::Block => "block",
            Tier::Flag => "flag",
            Tier::Judgment => "judgment",
            Tier::Advisory => "advisory",
            Tier::Off => "off",
        }
    }
}

/// One rule from the canonical set.
#[derive(Debug, Deserialize)]
pub struct Rule {
    /// Stable identifier; matches `harness.config.toml` keys.
    pub id: String,
    /// Short human label.
    pub title: String,
    /// Default tier before any project override.
    pub tier: Tier,
    /// Where the rule fires: `edit`, `plan`, or `review`.
    pub surface: String,
    /// Languages the rule applies to; `["*"]` for all.
    #[serde(default)]
    #[allow(dead_code)] // deserialized contract; consumed by per-language filtering later
    pub languages: Vec<String>,
    /// The rule, imperative and checkable.
    pub statement: String,
    /// Why the rule exists.
    #[allow(dead_code)] // deserialized contract; surfaced by `rules show` later
    pub rationale: String,
    /// Whether the rule is judged by the reviewer swarm rather than a deterministic check, so
    /// `swe-harness check` does not catch it - only the Stop-gate swarm does. The generated docs
    /// mark such a rule so they do not claim enforcement that the mechanical checker lacks.
    #[serde(default)]
    pub reviewer_judged: bool,
}

/// The full canonical rule set, as loaded from `rules.toml`.
#[derive(Debug, Default, Deserialize)]
pub struct RuleSet {
    /// Schema version of the rule file.
    #[serde(default)]
    #[allow(dead_code)] // deserialized contract; reserved for a version guard
    pub schema: u32,
    /// The rules, from the `[[rule]]` array-of-tables.
    #[serde(rename = "rule", default)]
    pub rules: Vec<Rule>,
}

impl RuleSet {
    /// Load the rule set from `path`.
    ///
    /// A missing file is not an error: the defaults apply. A file that exists but cannot be
    /// read or parsed IS an error and is surfaced, rather than silently falling back to
    /// defaults and hiding a malformed rule set.
    pub fn load(path: &Path) -> Result<Self> {
        // Read the file in one call, so a missing file is distinguished from a real read
        // error (such as a permission denial) without a time-of-check/time-of-use gap.
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            // Only an absent file falls back to defaults.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            // Any other read error surfaces rather than silently reverting to defaults.
            Err(error) => {
                return Err(error).with_context(|| format!("reading rules {}", path.display()));
            }
        };
        // Parse the canonical TOML, surfacing a parse failure.
        let set = toml::from_str(&text)
            .with_context(|| format!("parsing rules {}", path.display()))?;
        Ok(set)
    }

    /// Find a rule by id.
    pub fn get(&self, id: &str) -> Option<&Rule> {
        self.rules.iter().find(|rule| rule.id == id)
    }

    /// The effective tier for a rule id: the config override if present, else the
    /// canonical default, else `fallback` when the rule is absent from both.
    pub fn effective_tier(&self, id: &str, config: &HarnessConfig, fallback: Tier) -> Tier {
        // A project override wins over everything.
        if let Some(settings) = config.rule(id) {
            if let Some(tier) = settings.tier {
                return tier;
            }
        }
        // Otherwise use the canonical default, or the caller's fallback.
        self.get(id).map(|rule| rule.tier).unwrap_or(fallback)
    }
}
