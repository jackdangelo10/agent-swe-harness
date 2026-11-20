# Antigravity adapter

Antigravity (the Gemini IDE) reads project rules from `AGENTS.md`, `GEMINI.md`, or
`.agents/rules/*.md` in the workspace root (verified against antigravity.google/docs/rules,
2026-11-20). The harness already generates `AGENTS.md` from the canonical rule set, so
Antigravity picks up the rules with no extra file.

## Install

1. Keep `AGENTS.md` current with `swe-harness rules compile` (a commit hook is the easy
   way). Antigravity reads it from the workspace root automatically.
   - To keep it modular instead, copy the generated rules to `.agents/rules/harness.md`;
     Antigravity loads every `*.md` under `.agents/rules/`.
2. Add the deterministic gate with the universal git hook in `../git/` — `swe-harness check`
   blocks a commit on any blocking finding.

## Reviewer

For the judgment layer, point an Antigravity review at `reviewer/REVIEW.md` after a
non-trivial change. The instructions are agent-agnostic.

## Notes

- If both `AGENTS.md` and `GEMINI.md` exist, some Antigravity versions let `GEMINI.md` take
  precedence on conflicts. The harness writes only `AGENTS.md`, so there is no conflict
  unless you add a `GEMINI.md` yourself.
- Nested `AGENTS.md` files in subdirectories may need enabling under
  Settings -> Agent -> "Load nested AGENTS.md files".
