//! Coverage-preserving reviewer clustering and explicit model selection.

use anyhow::{bail, Result};
use crate::config::HarnessConfig;
use super::dimensions::Dimension;
use super::PrincipleVerdict;

/// Group the dimensions into agent clusters by change size: one combined agent for a small change,
/// one agent per dimension for a large one, and about `concurrency` clusters in between.
pub(super) fn cluster_dimensions<'a>(dims: &[&'a Dimension], files: usize, lines: usize, config: &HarnessConfig) -> Vec<Vec<&'a Dimension>> {
    let verify = &config.verify;
    if dims.is_empty() {
        return Vec::new();
    }
    // Budget enforcement combines rubrics; it never drops a review dimension.
    let desired = if files <= verify.small_change_files && lines <= verify.small_change_lines {
        1
    } else if files > verify.large_change_files || lines > verify.large_change_lines {
        dims.len()
    } else {
        verify.concurrency.max(1)
    };
    let groups = desired.min(verify.max_agents.max(1)).min(dims.len());
    let per = dims.len().div_ceil(groups);
    dims.chunks(per).map(<[&Dimension]>::to_vec).collect()
}

/// The strongest model among a cluster's dimensions, so a cluster is judged by the model its
/// hardest dimension warrants.
pub(super) fn cluster_model<'a>(cluster: &[&'a Dimension], config: &'a HarnessConfig) -> Result<&'a str> {
    let models: Vec<&str> = cluster.iter().map(|dim| dim.effective_model(&config.verify.models)).collect();
    if models.iter().any(|model| model_rank(model) == 0) && models.iter().any(|model| Some(model) != models.first()) {
        bail!("cannot rank mixed custom review models; use one model or a recognized family ID");
    }
    Ok(models.into_iter().max_by_key(|model| model_rank(model)).unwrap_or("haiku"))
}

/// Rank known model families; unknown mixed models require an explicit configuration.
fn model_rank(model: &str) -> u8 {
    if model.contains("fable") {
        4
    } else if model.contains("opus") {
        3
    } else if model.contains("sonnet") {
        2
    } else if model.contains("haiku") {
        1
    } else {
        0
    }
}

/// Require exactly one verdict for each expected dimension and no unrelated verdicts.
pub(super) fn validate_coverage(dims: &[&Dimension], verdicts: &[PrincipleVerdict]) -> Result<()> {
    if verdicts.len() != dims.len() || dims.iter().any(|dim| verdicts.iter().filter(|v| v.id == dim.id).count() != 1) {
        bail!("review verdicts must cover every requested dimension exactly once");
    }
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::verify::Verdict;

    fn dimension(id: &str, model: &str) -> Dimension {
        Dimension { id: id.into(), model: model.into(), may_block: false, deterministically_confirmed: false, rubric: String::new() }
    }

    #[test]
    fn a_cap_preserves_every_dimension_exactly_once() {
        let owned: Vec<_> = (0..14).map(|n| dimension(&n.to_string(), "haiku")).collect();
        let dims: Vec<_> = owned.iter().collect();
        for cap in [1, 2, 3, 13] {
            let mut config = HarnessConfig::default();
            config.verify.max_agents = cap;
            let groups = cluster_dimensions(&dims, 20, 9000, &config);
            assert!(groups.len() <= cap);
            assert_eq!(groups.into_iter().flatten().map(|d| &d.id).collect::<Vec<_>>(), dims.iter().map(|d| &d.id).collect::<Vec<_>>());
        }
    }

    #[test]
    fn fable_is_ranked_and_unknown_mixed_models_are_rejected() {
        let opus = dimension("a", "opus");
        let fable = dimension("b", "fable");
        let custom = dimension("c", "private-model");
        let config = HarnessConfig::default();
        assert_eq!(cluster_model(&[&opus, &fable], &config).unwrap(), "fable");
        assert!(cluster_model(&[&opus, &custom], &config).is_err());
        assert_eq!(cluster_model(&[&custom], &config).unwrap(), "private-model");
    }

    #[test]
    fn missing_duplicate_and_extra_verdicts_fail_closed() {
        let a = dimension("a", "sonnet");
        let b = dimension("b", "sonnet");
        let verdict = |id: &str| PrincipleVerdict { id: id.into(), verdict: Verdict::Pass, evidence: "checked".into() };
        assert!(validate_coverage(&[&a, &b], &[verdict("a"), verdict("b")]).is_ok());
        assert!(validate_coverage(&[&a, &b], &[verdict("a")]).is_err());
        assert!(validate_coverage(&[&a, &b], &[verdict("a"), verdict("a")]).is_err());
        assert!(validate_coverage(&[&a, &b], &[verdict("a"), verdict("c")]).is_err());
    }
}
