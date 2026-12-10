//! Compilation of the canonical rule set into the per-agent docs (CLAUDE.md, AGENTS.md).
//!
//! These docs are generated, never hand-edited: that is what keeps the three agents and
//! the validator from disagreeing about the rules.

use anyhow::{Context, Result};

use crate::cli::CompileArgs;
use crate::config::HarnessConfig;
use crate::rules::{Rule, RuleSet, Tier};

/// The static workspace-protocol section, shared by every target.
const WORKSPACE_PROTOCOL: &str = "\
## Workspace protocol

All transient output - plans, notes, brainstorming, handoffs, generated assets - lives
under `ai_workspace/`, never in source, `docs/`, or the repo root.

- Before implementing, open a brief in `ai_workspace/briefs/`. List every ambiguity, and
  do not write implementation code while a brief has open ambiguities - forward those
  questions to the user with options and tradeoffs.
- Before inventing a class, type, or paradigm, consult
  `ai_workspace/registry/concepts.toml`. Exact match -> reuse. Clear gap -> new concept.
  Near-match -> ambiguous; ask the user, do not guess.
- On an architectural choice, write an ADR in `ai_workspace/adr/` with the options and
  tradeoffs considered.

";

/// Which agent a compiled doc targets.
#[derive(Debug, Clone, Copy)]
enum Target {
    /// Claude Code (`CLAUDE.md`).
    Claude,
    /// Codex (`AGENTS.md`).
    Agents,
}

impl Target {
    /// The output filename for this target.
    fn filename(self) -> &'static str {
        match self {
            Target::Claude => "CLAUDE.md",
            Target::Agents => "AGENTS.md",
        }
    }

    /// A human label for the target, used in the generated footer.
    fn label(self) -> &'static str {
        match self {
            Target::Claude => "Claude Code",
            Target::Agents => "Codex and Antigravity",
        }
    }
}

/// The marker every generated doc carries in its header; its absence means a hand-written file.
const GENERATED_MARKER: &str = "Compiled from rules/rules.toml";

/// Compile the canonical rule set into every agent doc and write them.
///
/// A doc that already exists without the generated marker is hand-written and is never overwritten;
/// it is reported so the user can move custom rules into a `[docs] append` file instead. Returns
/// `Ok(true)` on success.
pub fn run(args: &CompileArgs) -> Result<bool> {
    // Load the project config (for effective tiers) and the canonical rule set.
    let config = HarnessConfig::load(&args.config)?;
    let ruleset = RuleSet::load(&args.rules)?;
    // Render and write each target's doc, never over a hand-written one.
    let mut skipped = Vec::new();
    for (name, content) in documents(&ruleset, &config) {
        if may_overwrite(name)? {
            std::fs::write(name, content).with_context(|| format!("writing {name}"))?;
        } else {
            skipped.push(name);
        }
    }
    if skipped.is_empty() {
        println!("compiled {} rules into CLAUDE.md and AGENTS.md", ruleset.rules.len());
    } else {
        println!(
            "compiled {} rules; kept {} (hand-written, no generated marker) - move custom rules into a [docs] append file in harness.config.toml, then recompile",
            ruleset.rules.len(),
            skipped.join(", ")
        );
    }
    Ok(true)
}

/// Whether the doc at `name` may be (over)written: it is absent, or it is a previously generated
/// file (carries the marker). A hand-written file is never clobbered.
fn may_overwrite(name: &str) -> Result<bool> {
    if !std::path::Path::new(name).exists() {
        return Ok(true);
    }
    let existing = std::fs::read_to_string(name).with_context(|| format!("reading {name}"))?;
    Ok(is_generated(&existing))
}

/// Whether a doc's text carries the generated marker, so regenerating it loses nothing hand-written.
pub fn is_generated(text: &str) -> bool {
    text.contains(GENERATED_MARKER)
}

/// Render every agent doc, returning each filename and its content.
///
/// Shared by `rules compile` (which writes to the current directory) and `init` (which
/// writes into a target directory).
pub fn documents(ruleset: &RuleSet, config: &HarnessConfig) -> Vec<(&'static str, String)> {
    [Target::Claude, Target::Agents]
        .into_iter()
        .map(|target| (target.filename(), render(ruleset, config, target)))
        .collect()
}

/// Render the full agent doc for `target` from the rule set and effective tiers.
fn render(set: &RuleSet, config: &HarnessConfig, target: Target) -> String {
    let mut out = String::new();
    // Generated-file header and the tier legend.
    out.push_str(&header());
    // The shared workspace protocol.
    out.push_str(WORKSPACE_PROTOCOL);
    // The three rule sections, each filtered by surface and tier.
    out.push_str("## Edit-time rules (the artifact)\n\n");
    render_section(&mut out, set, config, |rule, tier| {
        rule.surface == "edit" && tier != Tier::Advisory
    });
    out.push_str("\n## Plan-time and review rules (the decision)\n\n");
    render_section(&mut out, set, config, |rule, tier| {
        (rule.surface == "plan" || rule.surface == "review") && tier != Tier::Advisory
    });
    out.push_str("\n## Advisory (knowledge capture)\n\n");
    render_section(&mut out, set, config, |_rule, tier| tier == Tier::Advisory);
    // Project-defined content: facts and custom sections (config `[docs] append`) that let
    // the generated doc fully replace a hand-written one.
    out.push_str(&project_sections(config));
    // Footer naming the target this doc was generated for.
    out.push_str(&format!("\n<!-- generated for {} -->\n", target.label()));
    out
}

/// Read and concatenate the project's extra doc sections, verbatim, under their own content.
///
/// Each file in config `[docs] append` is included as-is (the repo structures its own
/// headings), resolved relative to the config's directory. A file that cannot be read is
/// reported rather than silently skipped.
fn project_sections(config: &HarnessConfig) -> String {
    let mut out = String::new();
    for path in &config.docs.append {
        // Resolve against the config's directory, so compiling for another directory finds them.
        match std::fs::read_to_string(config.repo_root().join(path)) {
            Ok(content) => {
                out.push('\n');
                out.push_str(content.trim_end());
                out.push('\n');
            }
            Err(error) => eprintln!("swe-harness: could not read doc section {path}: {error}"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// project_sections appends each readable doc file verbatim and skips a missing one.
    #[test]
    fn project_sections_appends_and_skips_missing() {
        let dir = std::env::temp_dir().join(format!("swe-compile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file = dir.join("facts.md");
        std::fs::write(&file, "## Facts\nrun: just test\n").expect("write");
        let mut config = HarnessConfig::default();
        // A readable file is appended verbatim.
        config.docs.append = vec![file.to_str().unwrap().to_string()];
        let out = project_sections(&config);
        assert!(out.contains("## Facts") && out.contains("run: just test"));
        // A missing file is reported and skipped, producing nothing.
        config.docs.append = vec![dir.join("nope.md").to_str().unwrap().to_string()];
        assert_eq!(project_sections(&config), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hand-written doc (no generated marker) is never overwritten; absent or generated ones are.
    #[test]
    fn may_overwrite_protects_hand_written_docs() {
        // Every generated doc carries the marker, so a regenerate recognizes its own output.
        assert!(header().contains(GENERATED_MARKER));
        let dir = std::env::temp_dir().join(format!("swe-overwrite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let absent = dir.join("absent.md");
        assert!(may_overwrite(absent.to_str().unwrap()).expect("absent is writable"));
        let hand = dir.join("hand.md");
        std::fs::write(&hand, "# my project rules\n").expect("write");
        assert!(!may_overwrite(hand.to_str().unwrap()).expect("hand-written is kept"));
        let generated = dir.join("gen.md");
        std::fs::write(&generated, header()).expect("write");
        assert!(may_overwrite(generated.to_str().unwrap()).expect("generated is overwritable"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The generated-file header and tier legend, shared by every target.
fn header() -> String {
    let mut out = String::new();
    out.push_str("<!--\n");
    out.push_str("  GENERATED FILE - do not edit by hand.\n");
    out.push_str("  Compiled from rules/rules.toml by `swe-harness rules compile`.\n");
    out.push_str("  Edit the rule in rules/rules.toml and recompile; hand edits are overwritten.\n");
    out.push_str("-->\n\n");
    out.push_str("# Engineering rules\n\n");
    out.push_str("These rules are enforced by the harness, not merely suggested. Each has a **tier**:\n\n");
    out.push_str("- **block** - a violation rejects the edit or commit.\n");
    out.push_str("- **flag** - a violation is logged and passes only with a recorded justification.\n");
    out.push_str("- **judgment** - no mechanical check; a reviewer judges it and forwards uncertainty to the user.\n");
    out.push_str("- **advisory** - pure guidance; never checked, never blocks.\n\n");
    out.push_str("Tiers and thresholds for this repo are set in `harness.config.toml`.\n\n");
    out
}

/// Append every rule that passes `include`, formatted as a bullet with its effective tier.
fn render_section<F>(out: &mut String, set: &RuleSet, config: &HarnessConfig, include: F)
where
    F: Fn(&Rule, Tier) -> bool,
{
    for rule in &set.rules {
        // Resolve the effective tier for this project.
        let tier = set.effective_tier(&rule.id, config, rule.tier);
        // Disabled rules never appear; otherwise apply the section filter.
        if tier == Tier::Off || !include(rule, tier) {
            continue;
        }
        // A rule with no deterministic check is marked so the doc does not overclaim enforcement.
        let enforcement = if rule.reviewer_judged { " *(reviewer-judged; no mechanical check)*" } else { "" };
        out.push_str(&format!(
            "- **{}** - *{}* - {}{}\n",
            rule.title,
            tier.label(),
            rule.statement,
            enforcement
        ));
    }
}
