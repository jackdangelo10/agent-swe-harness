# adapters/

Thin bindings that wire the agent-agnostic `swe-harness` validator into each enforcement
surface. The validator is the single source of truth; an adapter only decides when and on
what to run it.

- `git/` — a `pre-commit` hook, the universal layer that behaves identically under every
  agent. Blocks a commit on any blocking finding.
- `claude-code/` — a `PostToolUse` hook snippet for Claude Code, for instant feedback at
  edit time instead of waiting for the commit.

Codex (`AGENTS.md`) and Antigravity adapters land in a later phase; both can fall back to
the git hook today.
