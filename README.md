# agent-swe-harness

A harness that makes generic LLM coding agents (Claude Code, Antigravity, Codex) hold to
software-engineering discipline they otherwise drop as a repository grows: reuse over
reimplementation, sound abstractions, feature-oriented organization, strong typing,
functional comments, and interviewing the user on ambiguity instead of guessing.

Rules are **active, not advisory** — they run, block, and inject at the moment of the
relevant action, tiered by how mechanically checkable each one is.

## Map

- `DESIGN.md` — the full design: philosophy, tiers, architecture, rule catalog, roadmap.
- `rules/rules.toml` — the canonical rule set, the single source of truth.
- `rules/README.md` — how rules compile to each agent's docs and how tiers resolve.
- `harness.config.toml` — per-project language selection and tier/threshold overrides.
- `CLAUDE.md` — agent-facing rules, generated from `rules/rules.toml`.
- `ai_workspace/` — the agent's scratch and memory (briefs, ADRs, concept registry);
  see its `README.md`.

## Enforcement model (in one breath)

Three layers — prevention (guidance injected at the right moment), detection (a standalone
`swe-harness` validator wired into git pre-commit and each agent's edit hook), correction
(a plan-time interview gate and a reviewer subagent) — across two surfaces, edit-time and
plan-time. Tiers: **block** (reject), **flag** (warn, pass only with a recorded
justification), **judgment** (reviewer, which forwards uncertainty to the user).

## Status

Phase 0 (foundations) is in place: config schema, workspace conventions, canonical rule
set, and generated agent docs. The validator CLI and adapters are the next phases — see
`DESIGN.md` §12.
