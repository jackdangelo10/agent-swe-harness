# agent-swe-harness

A harness that makes generic LLM coding agents hold to software-engineering discipline they
otherwise drop as a repository grows: reuse over reimplementation, sound abstractions,
feature-oriented organization, strong typing, functional comments, and interviewing the user
on ambiguity instead of guessing.

Rules are **active, not advisory** — they run, block, and inject at the moment of the
relevant action, tiered by how mechanically checkable each one is. On Claude Code the harness
goes further: it **forces the agent to spend dedicated verification agents** on these
principles before a task can finish. Codex and Antigravity get the portable surface
(generated rule docs + the git pre-commit gate).

See [DESIGN.md](DESIGN.md) for the full design.

## Install into an existing repo (two commands)

```bash
# 1. Install the CLI once (builds from GitHub, puts `swe-harness` on your PATH)
cargo install --git https://github.com/<you>/agent-swe-harness

# 2. From inside the repo you want to harness:
cd /path/to/your-repo && swe-harness init .
```

`init` scaffolds everything and never clobbers existing files:

- `harness.config.toml`, `rules/rules.toml` — the rule set and per-repo tiers
- `ai_workspace/` — briefs, ADRs, the concept registry, glossary
- `CLAUDE.md` / `AGENTS.md` — generated agent rule docs
- `.claude/settings.json` — the three Claude Code hooks (PostToolUse, Stop, SessionStart);
  if that file already exists, the hooks are **merged** into it, keeping your own hooks and
  settings (idempotent on a re-run)
- `.claude/skills/swe-verify/` — the per-principle verification swarm
- `.claude/agents/harness-reviewer.md` — the judgment-layer reviewer
- appends the transient paths to `.gitignore`

Then open the repo in Claude Code, **trust the workspace**, and run `/hooks` to confirm.

> Prerequisite: [Rust](https://rustup.rs) (`rustup`, not `brew install rust`). Generated Claude hooks also search Cargo’s bin directory when the hook shell starts with a minimal PATH.

## Enforcement model (in one breath)

Three layers — prevention (guidance injected at the right moment), detection (the standalone
`swe-harness` validator wired into git pre-commit and the Claude Code edit hook), correction
(a plan-time interview gate, the reviewer subagent, and the live verification swarm) — across
two surfaces, edit-time and plan-time. Tiers: **block** (reject), **flag** (warn, pass only
with a recorded justification), **judgment** (reviewer, which forwards uncertainty to the
user), **advisory** (pure guidance).

On Claude Code this is live: a **PostToolUse** hook checks each edit, a **Stop** hook refuses
to let the turn end until the change set has a sealed, passing verdict, and the **swe-verify**
skill fans out one verification agent per principle — each on a cost-appropriate model (Haiku
for mechanical checks, Sonnet for reasoning, Opus for the hardest abstraction call).

## Map

- `DESIGN.md` — the full design: philosophy, tiers, architecture, rule catalog, roadmap.
- `rules/rules.toml` — the canonical rule set, the single source of truth.
- `harness.config.toml` — per-project language selection and tier/threshold overrides.
- `CLAUDE.md` / `AGENTS.md` — agent-facing rules, generated from `rules/rules.toml`.
- `ai_workspace/` — the agent's scratch and memory (briefs, ADRs, concept registry).
- `adapters/` — per-agent bindings (git, Claude Code hooks + skill, Codex, Antigravity).
- `reviewer/REVIEW.md` — the agent-agnostic judgment-layer reviewer.

## Commands

```
swe-harness init [dir]                     # scaffold the harness + live layer into a repo
swe-harness uninstall [dir]                # reverse init: remove exactly what it installed
swe-harness check [paths]                  # the deterministic gate (non-zero on a block)
swe-harness lint [paths]                   # installed external linters (clippy/tsc/mypy/ruff/…)
swe-harness score [paths]                  # the scorecard
swe-harness plan new <slug> | status       # author briefs; report open-ambiguity state
swe-harness registry list | check          # inspect/verify the concept registry
swe-harness deps <crates|npm|pypi> <pkg>   # latest version from the registry
swe-harness rules compile                  # regenerate CLAUDE.md / AGENTS.md
swe-harness verify status                  # the verification gate's current reading
swe-harness baseline update                # freeze today's rule hits (the adoption ratchet)
swe-harness offload status | exec | task   # send mechanical work to cheaper tools or no model
swe-harness hook <post-edit|pre-tool-use|stop|session-start>   # the Claude Code hook handlers
```

**Adopting on an existing repo:** run `swe-harness baseline update` once to grandfather the
hits the codebase already has. Block-tier rules then apply fully to new and edited files
while the legacy debt is tracked in `.harness/baseline` and can only shrink. See DESIGN.md
§4.8.

Justify a flag with a `harness:allow <rule_id> reason=...` comment in the file.

## Languages

TypeScript/JavaScript, Python, Rust, Go, and GDScript (Godot). After `init`, set the active
set in `harness.config.toml`, e.g. `languages = ["gdscript"]` for a Godot project.

## Adapting to a repo

`harness.config.toml` lets the harness fit a repo's own shape (see DESIGN.md §5):

- `[files] include/exclude` — globs for which files count as code (leave out generated/vendored).
- `[workspace] briefs/registry` — override those paths, or set either to `""` to disable it.
- `[docs] append` — Markdown files compiled verbatim into `CLAUDE.md`/`AGENTS.md`, so the
  generated file can carry project facts and fully replace a hand-written one.
- `[[guard.rule]]` — the PreToolUse command guard: deny/ask on shell commands by regex, with
  an env escape hatch, staged-path protection ("never commit a `.pem`"), and commit-message
  requirements.
- `[[check.ban]]` / `[[check.path_rule]]` / `[[check.structure]]` / `[[check.script]]` —
  project-defined checks: ban a regex (scoped by globs, with exemptions), path-scope a pattern
  to folders, require files per folder, or run an escape-hatch script whose output becomes
  findings. `swe-harness check --parity "<cmd>"` confirms the harness matches the script it
  replaces, so a repo can express its whole hand-written checker in config and retire it.
- `[baseline]`, `[verify]`, `[rules.*]` — the ratchet, swarm sizing/models, and per-rule tiers.

## Status

Phases 0–5 are implemented and the harness passes its own rules (`check .` is clean,
clippy-clean via `lint`), self-verified by its own swarm. Remaining checks and per-directory
monorepo config are listed under `DESIGN.md` §12.

## Claude usage controls

Upgrade the binary with `cargo install --path . --force` from this checkout and
rerun `swe-harness init .` in the project. Open Claude Code at the trusted project
root or run `/reload-plugins`. Use `/harness-status` to confirm routing is active.
The plugin requires Claude Code 2.1.334 or newer. Rerunning `init` upgrades any
harness file still identical to a version an earlier release installed, keeps every
file the project edited (and says which), and recompiles generated `CLAUDE.md` /
`AGENTS.md` from the repo's own rules and config; a second run changes nothing.

The default main model is Sonnet. Reader workers use Haiku. Reasoning workers
use Opus or explicitly requested Fable, with eight premium requests per loop.
The main conversation can request a bounded reasoning phase. Configure the
plugin options through Claude Code. Request records and handoffs live under
`ai_workspace/efficiency/`. New projects compact at 150,000 tokens. Use
`/harness-compact` for earlier summarization and `/harness-new-topic` after
saving a completed handoff. Terminal sessions can switch directly. Other
clients display the saved handoff path and use their native new-chat control.

## Offloading mechanical work

`swe-harness offload` keeps Claude usage for design, debugging, and real coding by sending
work no model can get wrong somewhere cheaper. Claude is told about it through the generated
rules and decides which tasks qualify.

```
swe-harness offload status                           # which tools are installed and usable
swe-harness offload exec -- cargo test               # no model: run, wait, print exit status + log tail
swe-harness offload task draft "..." --input d.txt   # commit / PR / report text from inputs
swe-harness offload task digest "..." --input log    # summarize a long log
swe-harness offload task move "..."                  # file moves and renames, references updated
swe-harness offload task replace "..."               # an exact mechanical replacement
```

`task` tries the executors cheapest first and uses the first that is installed and succeeds:
ollama (text only, once `[offload]` names a pulled model), Antigravity's `agy`, then codex.
Any combination works: a tool that is missing or signed out is skipped, with the sign-in
command shown. `--level low|medium|high` picks the model; Antigravity's is resolved from its
live `agy models` list, so a renamed model needs no config change. Antigravity edits under a
session-only allowlist of file-management commands and falls through to codex if it needs more. If none succeeds the command exits non-zero and Claude does the task itself.
Text tasks run in an empty directory and cannot touch the repo. An edit executor that moves
a git ref is a hard error, and whatever it changes faces the same verification gate as any
other edit. Run git commands directly: they need no model and must pass the commit guards.
There is no quota accounting; a tool that is out of quota fails and the next one is tried.
Executors are configured under `[offload]` in `harness.config.toml` (ADR 0012).
