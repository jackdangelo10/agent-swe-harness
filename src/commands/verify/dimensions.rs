//! The verification dimensions, loaded from `rules/verify_dimensions.toml`.
//!
//! Each dimension is one principle the swarm judges, carrying the rubric sent to its agent, the
//! canonical model, and two flags: whether it may return `blocked`, and whether the deterministic
//! checker already proves it (so `verify run` can auto-pass it when `check` is clean). This is the
//! single source the harness and the skill share, so the rubric text never drifts between them.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

/// One verification dimension: a principle the swarm judges, with its rubric and model.
#[derive(Debug, Clone, Deserialize)]
pub struct Dimension {
    /// Stable key; also the verdict id the agent returns.
    pub id: String,
    /// Canonical default model; `[verify.models]` in the project config overrides it.
    pub model: String,
    /// Whether this dimension may return `blocked` (a user-call ambiguity) rather than pass/fail.
    #[serde(default)]
    pub may_block: bool,
    /// Whether the deterministic `swe-harness check` already proves this dimension.
    #[serde(default)]
    pub deterministically_confirmed: bool,
    /// What the agent judges, sent to it with the diff.
    pub rubric: String,
}

impl Dimension {
    /// The effective model for this dimension, honoring a per-project override.
    pub fn effective_model<'a>(&'a self, overrides: &'a BTreeMap<String, String>) -> &'a str {
        overrides.get(&self.id).map(String::as_str).unwrap_or(&self.model)
    }
}

/// The dimension set as loaded from the canonical file (the `[[dimension]]` array).
#[derive(Debug, Deserialize)]
struct DimensionSet {
    /// Every dimension declared in the file.
    #[serde(default, rename = "dimension")]
    dimensions: Vec<Dimension>,
}

/// Load the verification dimensions from `path` (`rules/verify_dimensions.toml`).
pub fn load(path: &Path) -> Result<Vec<Dimension>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let set: DimensionSet = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(set.dimensions)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A per-project override wins over the canonical model; an unlisted dimension keeps its own.
    #[test]
    fn effective_model_honors_overrides() {
        let dim = Dimension {
            id: "typing".to_string(),
            model: "haiku".to_string(),
            may_block: false,
            deterministically_confirmed: false,
            rubric: String::new(),
        };
        let mut overrides = BTreeMap::new();
        assert_eq!(dim.effective_model(&overrides), "haiku");
        overrides.insert("typing".to_string(), "sonnet".to_string());
        assert_eq!(dim.effective_model(&overrides), "sonnet");
    }

    /// The canonical dimension file parses and carries the expected flags.
    #[test]
    fn canonical_file_parses() {
        let dims = load(Path::new("rules/verify_dimensions.toml")).expect("load dimensions");
        assert!(dims.len() >= 10, "all dimensions load");
        let abstraction = dims.iter().find(|d| d.id == "abstraction").expect("abstraction present");
        assert!(abstraction.may_block, "abstraction may block");
        assert_eq!(abstraction.model, "opus");
        let errors = dims.iter().find(|d| d.id == "errors").expect("errors present");
        assert!(errors.deterministically_confirmed, "errors is deterministically confirmed");
    }
}
