# Claude Code adapter

This is the live enforcement surface: it wraps Claude Code so the engineering principles are
*forced*, not merely suggested. Three hooks and one skill turn the `swe-harness` binary into a
harness around the agent.

## What gets installed

- **`settings.snippet.json`** — four hooks, merged into `.claude/settings.json`:
  - **`PostToolUse`** (on `Edit`/`Write`/`MultiEdit`) → runs `swe-harness hook post-edit`,
    which checks the file Claude just edited. A blocking violation (emoji, missing module
    blurb, swallowed error, …) exits non-zero and feeds the reason back so Claude must fix it
    before continuing. Flag-tier findings are surfaced as non-blocking context.
  - **`PreToolUse`** (on `Bash`) → runs `swe-harness hook pre-tool-use`, the command guard:
    before a shell command runs, the `[[guard.rule]]` deny/ask rules can block it or ask the
    user, with a reason. A no-op when no guard rules are configured.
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

The easy path — one command installs everything, including these hooks and the skill:

```
cargo install --git <harness-repo-url>   # one-time: puts `swe-harness` on PATH
cd /path/to/your-repo && swe-harness init .
```

`init` writes the four hooks, `.claude/skills/swe-verify/`, and
`.claude/agents/harness-reviewer.md`, and appends the transient paths to `.gitignore`. It
never clobbers: on a fresh repo the hooks become `.claude/settings.json`; if that file already
exists, the hooks are **merged** into it, keeping your own hooks and settings, and a re-run
adds nothing. A settings file that is not valid JSON is left untouched with a note to merge by
hand. Then open the repo in Claude Code, trust the workspace, and run `/hooks` to confirm.

`swe-harness uninstall` reverses all of it — it removes the harness hooks (keeping your own),
the scaffold files, the `.gitignore` lines, the skill, and the agent, and prunes the
directories that become empty. A `CLAUDE.md`/`AGENTS.md` you have replaced with hand-written
content (no longer carrying the harness marker) is kept, not deleted.

The hook commands call a bare `swe-harness`, so it must be on PATH (which `cargo install`
handles). If a hook can't find it, use the absolute path to the binary instead.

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

- The gate is scoped to the files the agent edited this session: the PostToolUse hook records
  each edited path into a ledger (`ai_workspace/verification/touched.txt`) and the gate keys on
  a fingerprint of those files, not the whole uncommitted tree — so pre-existing dirty files
  and `swe-harness init`'s own output never trip it. A passing seal clears the ledger. The
  ledger and verdict records live under `ai_workspace/verification/` (gitignored).
- Enforcement channels the honest path; it cannot stop an agent that fabricates verdicts. It
  makes skipping verification impossible and makes doing it the path of least resistance.
- The git `pre-commit` hook in `../git/` remains the language-agnostic backstop at commit time.
