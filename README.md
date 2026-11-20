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

## Commands

Built with `cargo build --release`; the binary is `target/release/swe-harness`.

- `swe-harness check [paths]` — run the deterministic checks; exits non-zero on a blocking
  finding. This is the gate (git pre-commit, CI).
- `swe-harness lint [paths]` — run the installed external linters (clippy, tsc, mypy, ruff,
  go vet, gdlint) for the repo's languages; findings are flags, missing tools are skipped.
- `swe-harness score [paths]` — the scorecard: files by language, line and directory
  metrics, finding counts, workspace metrics.
- `swe-harness plan new <slug>` / `plan status` — author task briefs and report their
  open-ambiguity state.
- `swe-harness registry list` / `registry check` — inspect the concept registry and verify
  its locations still exist.
- `swe-harness deps <crates|npm|pypi> <package>` — report a package's latest version from
  its registry.
- `swe-harness rules compile` — regenerate `CLAUDE.md` and `AGENTS.md` from
  `rules/rules.toml`.

Justify a flag with a `harness:allow <rule_id> reason=...` comment in the file.

## Status

Phases 0–4 are implemented and the harness passes its own rules (`check .` is clean, and it
is clippy-clean via `lint`). Remaining checks and a `swe-harness init` scaffolder are listed
under `DESIGN.md` §12 "Not yet implemented". Adapters for git, Claude Code, Codex, and
Antigravity live in `adapters/`; the agent-agnostic reviewer is `reviewer/REVIEW.md`.
