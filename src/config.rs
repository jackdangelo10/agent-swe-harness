//! Loading and interpretation of `harness.config.toml`.
//!
//! Exposes the per-project settings the checks need. The config may contain
//! more than this module models (for example the per-language typing tables);
//! serde ignores unknown keys, so the full file still parses.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::rules::Tier;

/// Per-project configuration: active languages, workspace settings, and rule overrides.
#[derive(Debug, Default, Deserialize)]
pub struct HarnessConfig {
    /// Languages active in this repository.
    #[serde(default)]
    #[allow(dead_code)] // deserialized contract; consumed by language filtering in a later phase
    pub languages: Vec<String>,
    /// Where transient agent output must live.
    #[serde(default)]
    pub workspace: WorkspaceConfig,
    /// Optional glossary location.
    #[serde(default)]
    #[allow(dead_code)] // deserialized contract; consumed by the scorecard
    pub glossary: Option<GlossaryConfig>,
    /// Per-rule overrides, keyed by rule id.
    #[serde(default)]
    pub rules: BTreeMap<String, RuleSettings>,
    /// The ratchet baseline of grandfathered rule hits.
    #[serde(default)]
    pub baseline: BaselineConfig,
}

/// Baseline settings: where the grandfathered-hit counts live.
#[derive(Debug, Deserialize)]
pub struct BaselineConfig {
    /// The baseline file path, relative to the repo root.
    #[serde(default = "default_baseline_path")]
    pub path: String,
}

impl Default for BaselineConfig {
    /// The default baseline location, `.harness/baseline`.
    fn default() -> Self {
        Self { path: default_baseline_path() }
    }
}

/// The default baseline file path.
fn default_baseline_path() -> String {
    ".harness/baseline".to_string()
}

/// Workspace settings: the directory for transient output and whether it is enforced.
#[derive(Debug, Deserialize)]
pub struct WorkspaceConfig {
    /// The workspace directory name.
    #[serde(default = "default_workspace_dir")]
    pub dir: String,
    /// When true, transient files are allowed outside the workspace.
    #[serde(default)]
    pub allow_transient_outside: bool,
}

impl Default for WorkspaceConfig {
    /// The default workspace: `ai_workspace`, enforced.
    fn default() -> Self {
        Self { dir: default_workspace_dir(), allow_transient_outside: false }
    }
}

/// The default workspace directory name.
fn default_workspace_dir() -> String {
    "ai_workspace".to_string()
}

/// Glossary settings: where human-facing knowledge entries live.
#[derive(Debug, Deserialize)]
pub struct GlossaryConfig {
    /// The glossary directory.
    #[allow(dead_code)] // deserialized contract; consumed by the scorecard
    pub dir: String,
}

/// A single rule's per-project override: an optional tier and optional thresholds.
///
/// Unknown keys (such as the per-language tables under `[rules.typing]`) are ignored,
/// so an entry that is not a flat rule simply yields the defaults here.
#[derive(Debug, Default, Deserialize)]
pub struct RuleSettings {
    /// Overridden tier, if any.
    #[serde(default)]
    pub tier: Option<Tier>,
    /// Overridden line limit for `file_length`.
    #[serde(default)]
    pub max_lines: Option<usize>,
    /// Overridden sibling-file limit for `dir_file_count`.
    #[serde(default)]
    pub max_files: Option<usize>,
    /// Overridden token threshold for `duplication`.
    #[serde(default)]
    pub min_tokens: Option<usize>,
}

impl HarnessConfig {
    /// Load the config from `path`. A missing file yields the defaults.
    pub fn load(path: &Path) -> Result<Self> {
        // Treat a missing config as "all defaults" rather than an error.
        if !path.exists() {
            return Ok(Self::default());
        }
        // Read and parse the TOML into the typed config.
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading config {}", path.display()))?;
        let config = toml::from_str(&text)
            .with_context(|| format!("parsing config {}", path.display()))?;
        Ok(config)
    }

    /// The configured override for a rule id, if the config names it.
    pub fn rule(&self, id: &str) -> Option<&RuleSettings> {
        self.rules.get(id)
    }
}
