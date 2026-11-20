# Claude Code adapter

This is the live enforcement surface: it wraps Claude Code so the engineering principles are
*forced*, not merely suggested. Three hooks and one skill turn the `swe-harness` binary into a
harness around the agent.

## What gets installed

- **`settings.snippet.json`** — three hooks, merged into `.claude/settings.json`:
  - **`PostToolUse`** (on `Edit`/`Write`/`MultiEdit`) → runs `swe-harness hook post-edit`,
    which checks the file Claude just edited. A blocking violation (emoji, missing module
    blurb, swallowed error, …) exits non-zero and feeds the reason back so Claude must fix it
    before continuing. Flag-tier findings are surfaced as non-blocking context.
  - **`Stop`** → runs `swe-harness hook stop`. This is the core of the enforcement: it refuses
    to let Claude end its turn while the current change set is unverified or has a failed
    verification. It tells Claude to run the `swe-verify` skill. A loop guard
    (`stop_hook_active`) ensures it never blocks twice in a row.
  - **`SessionStart`** → runs `swe-harness hook session-start`, injecting the live rules
    reminder, the current gate state, and any open brief ambiguities into the session.
- **`skills/swe-verify/SKILL.md`** — the verification swarm, installed to `.claude/skills/`.
  When the Stop gate blocks, Claude runs this skill: it fans out **one dedicated verification
  agent per engineering principle**, each judging the change and returning a verdict, then
  seals the verdicts so the gate releases. This is where the harness spends agents and tokens
  on discipline.
- **`agents/harness-reviewer.md`** — the judgment-layer reviewer subagent (right abstraction,
  reuse, organization), for deeper review beyond the per-principle swarm.

## Install

1. Build the binary: `cargo build --release` (or put `swe-harness` on `PATH` and replace
   `${CLAUDE_PROJECT_DIR}/target/release/swe-harness` with `swe-harness` in the snippet).
2. Merge `settings.snippet.json` into `.claude/settings.json` (create it if absent).
3. Copy `skills/swe-verify/` to `.claude/skills/swe-verify/`.
4. Copy `agents/harness-reviewer.md` to `.claude/agents/` if you want the reviewer.
5. Trust the workspace when prompted, then confirm with `/hooks` that the three hooks are
   registered.

Note: `swe-harness init` currently scaffolds the config, canonical rules, `ai_workspace/`
conventions, the reviewer, and the generated agent docs — but not yet these Claude Code
hooks or the `swe-verify` skill. Install those by hand with steps 2–4 above for now
(wiring them into `init` is tracked in DESIGN.md §12).

## The enforcement loop

```
Claude edits a file
  -> PostToolUse: blocking violation? feed it back, Claude fixes it now.
Claude tries to finish the task
  -> Stop: is this change set verified?
       no  -> block: "run swe-verify" -> swarm fans out one agent per principle
              -> seal verdicts -> gate passes -> Claude may finish
       fail -> block: "fix the cited principle, re-verify"
       blocked (abstraction ambiguity) -> allow stop so Claude asks the user
       yes/clean -> allow: Claude finishes
```

## Scope and limits

- The gate keys on a fingerprint of the uncommitted change set (git diff + untracked files).
  Any further edit invalidates a sealed record, so verification always reflects the real
  current state. Verdict records live under `ai_workspace/verification/` (gitignored).
- Enforcement channels the honest path; it cannot stop an agent that fabricates verdicts. It
  makes skipping verification impossible and makes doing it the path of least resistance.
- The git `pre-commit` hook in `../git/` remains the language-agnostic backstop at commit time.
