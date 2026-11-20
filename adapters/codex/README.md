# Codex adapter

Codex reads an `AGENTS.md` at the repository root automatically. The harness generates that
file from the canonical rule set, so no extra wiring is needed for the rules.

## Install

1. Keep `AGENTS.md` current by running `swe-harness rules compile` whenever
   `rules/rules.toml` changes (a commit hook is the easy way).
2. Add the deterministic gate with the universal git hook in `../git/` — `swe-harness check`
   blocks a commit on any blocking finding, the same under Codex as anywhere else.

## Reviewer

For the judgment layer, point a Codex review at `reviewer/REVIEW.md` after a non-trivial
change. It is agent-agnostic: the same instructions the Claude Code `harness-reviewer`
subagent follows.

## Note

Codex's hook surface is thinner than Claude Code's, so the git `pre-commit` hook is the
reliable enforcement point here rather than an edit-time hook.
