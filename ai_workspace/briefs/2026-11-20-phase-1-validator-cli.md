# Brief: Phase 1 — the swe-harness validator CLI (Rust)

Date: 2026-11-20
Status: resolved

## Understanding

Build the `swe-harness` CLI in Rust: the agent-agnostic core that enforces the rule set.
Phase 1 delivers the deterministic core, not the external-tool flaggers.

- `check` — walk source paths, run the deterministic (pure-Rust) rules, emit a tiered
  report, exit non-zero on a blocking finding.
- `rules compile` — render `rules/rules.toml` into the per-agent docs (CLAUDE.md,
  AGENTS.md), replacing the hand-written CLAUDE.md with a generated one.
- Adapters: a git pre-commit hook (the universal layer) and a Claude Code PostToolUse
  snippet.

## Ambiguities

None blocking. The scoping questions below are resolved by the roadmap (DESIGN.md §12),
not open for the user:

- External-tool flaggers (tsc, mypy, clippy, jscpd, import cycles) are Phase 2, not now.
- Flag-tier justification enforcement is Phase 2; in Phase 1, flags warn but do not block.
- The Rust toolchain is not installed in this session, so the build is written but not yet
  compiled or tested here.

## Options and tradeoffs

- Config parsing: fully typed vs. raw `toml::Value`. Chose typed structs for the fields
  Phase 1 uses, with serde ignoring unknown keys so the full config (including the typing
  sub-tables) still parses. Keeps the code strongly typed per the harness's own rule.
- Deterministic checks to implement first: emojis, module blurb, file length, directory
  file count, and transient-file placement. These are language-agnostic or need only
  comment-syntax knowledge, so they need no external toolchain.

## Chosen approach

Feature-organized modules, each file small and single-purpose:
`cli`, `config`, `rules` (+ `rules/compile`), `lang`, `report`, `check` (+ one file per
check under `check/`). Checks return raw findings; the orchestrator attaches the effective
tier (config override, else canonical default).

## Affected concepts

- `Validator` — moves from planned to real code under `src/`; registry updated.
- `Adapter` — git pre-commit and Claude Code PostToolUse land under `adapters/`.

## Dependencies

Versions verified against the network, not model memory (deps_currency):

- `clap` 4 (derive) — latest 4.6.x, MSRV 1.85.
- `toml` 0.8 — latest 0.8.x.
- `serde` 1, `serde_json` 1, `anyhow` 1, `walkdir` 2 — stable majors.
