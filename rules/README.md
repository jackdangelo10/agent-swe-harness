# rules/

The canonical rule set and the agent-facing docs compiled from it.

## Layout

- `rules.toml` — the single source of truth. Every harness rule, with its statement,
  rationale, default tier, surface, and applicable languages.

## How it flows

```
rules/rules.toml ──(swe-harness rules compile)──> CLAUDE.md      (Claude Code)
                                                   AGENTS.md      (Codex)
                                                   <antigravity>  (Antigravity)
```

The agent-facing docs are **generated, never hand-edited**. Editing `CLAUDE.md` directly
will be overwritten on the next compile and is how the three agents drift apart. Change a
rule in `rules.toml` and recompile.

## How a rule is enforced

`rules.toml` sets each rule's **default tier**. `harness.config.toml` at the repo root may
**override** that tier or its thresholds per project, and selects which languages are
active. The config never restates a rule's text.

- `block` — deterministic; a violation rejects the edit or commit.
- `flag` — detectable-but-fuzzy; a violation warns and is logged, and passes only with a
  recorded justification (an ADR id or an inline `harness:allow <id> reason=...` pragma).
- `judgment` — no mechanical check; routed to the reviewer subagent, which forwards
  genuine uncertainty to the user.
- `advisory` — pure guidance; compiled into the agent docs, never checked, never blocks.
  The weakest rung, for knowledge-capture nudges like the glossary.

## Adding a rule

1. Append a `[[rule]]` block to `rules.toml` with a unique `id`.
2. If the repo needs a non-default tier or threshold, add an override in
   `harness.config.toml` keyed by that `id`.
3. Recompile the agent docs.
