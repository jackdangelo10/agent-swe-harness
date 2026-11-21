---
name: swe-verify
description: Mandatory verification gate for the agent-swe-harness. Run before finishing ANY task that changed code. It fans out one dedicated verification agent per engineering principle to judge the current change, forwards genuine abstraction ambiguity to the user, and seals the verdicts so the Stop gate releases. The Stop hook blocks the turn from ending until this has run and the gate passes.
---

# swe-verify — the verification swarm

You are running the harness's verification gate. Your job is to spend dedicated agents and
tokens proving the current change obeys every engineering principle, then seal the result.
Do not shortcut this and do not seal a verdict you did not actually have an agent judge: the
whole point of the harness is that discipline costs compute and you pay it honestly. The
Stop hook will not let you finish until a passing record exists for the exact current
change set.

## Two paths

- **Routine work (this skill).** Judge the change with the per-principle agents below and seal
  manually. The main gate is trusted-optional: it accepts a passing record whether sealed here or
  by `verify run`, so you pay the in-session agent cost, not a per-edit `claude -p` run.
- **`swe-harness verify run`** is the attested path: the harness spawns the agents itself and seals
  a tool-produced record. Use it when you want that guarantee.
- **Merging a subagent lane** is gated separately and stays strict: run `swe-harness verify lane
  <branch>` first (it seals an attested record for the lane's tip), then `git merge <branch>`.

## 1. Scope the change

```
swe-harness verify changed
```

`verify changed` lists exactly the files the agent has edited this session — the gate is
scoped to these, not the whole uncommitted tree, so pre-existing dirty files are not your
concern. If it is empty, there is nothing to verify — stop. Otherwise read each listed file
in full, and run `git diff HEAD -- <those files>` for the specific changes, before fanning
out, so your agent prompts carry real context.

## 2. Size the verification to the change

Verification cost must scale with the change — a one-line fix must not launch the same swarm
as a new subsystem. Decide the fan-out before spawning anything.

First, read the optional `[verify]` table in `harness.config.toml` (use these defaults if it
is absent): `small_change_files = 2`, `small_change_lines = 40`, `large_change_files = 8`,
`large_change_lines = 400`, `concurrency = 4`, `max_agents = 13`,
`skip_deterministically_confirmed = true`, and a `[verify.models]` table of per-dimension
model overrides (default `abstraction=opus`, `reuse/extensibility/registry=sonnet`, the rest
`haiku`).

Then run the deterministic checker once — it is free and already proves the mechanical rules.
Scope it to the change with `--changed` so pre-existing violations elsewhere in the repo do not
mask a clean change set (the whole repo is still evaluated for cross-file context; only findings
in the changed files are reported):

```
swe-harness check --changed
```

Measure the change from `git diff HEAD --stat -- <changed files>` (file count and line count),
and choose:

- **Small** (≤ `small_change_files` files AND ≤ `small_change_lines` lines): **one** agent
  judges every dimension in a single pass. No fan-out.
- **Large** (> `large_change_files` files OR > `large_change_lines` lines, or a new
  module/subsystem): the **full per-principle fan-out**, one agent per dimension.
- **Medium** (anything between): cluster the dimensions into ~3–5 agents (abstraction+reuse;
  structure+file_size+naming; typing+errors; comments+docs_sync; tests+deps+extensibility+
  registry), scaling the count to the change.

Two rules cut the cost further, always:
- **Skip what the deterministic check confirmed.** If `swe-harness check` passed clean and
  `skip_deterministically_confirmed` is true, the dimensions it covers — `comments`,
  `file_size`, `structure`, `errors`, `reuse` — are already proven. Do not spend an agent
  re-judging them; in the single-agent and clustered cases, fold only a one-line confirmation
  into the agent's rubric. Spend agents on the judgment dimensions the checker cannot decide:
  `abstraction`, `typing` (depth/escape-hatches), `naming` (intent), `tests`, `deps`,
  `extensibility`, `registry`, `docs_sync`, and `intent` (code that works but is probably not
  what was meant). `intent` is never deterministically confirmed, so it is never skipped.
- **Never exceed `concurrency` agents at once**, nor `max_agents` total. If the fan-out is
  larger than `concurrency`, run it in waves.

## 3. Fan out — on the right model

Spawn the agents you decided on, in parallel up to the concurrency cap, each with the changed
files, the diff, and its rubric. Pass each dimension's configured `model` (mechanical → haiku,
reasoning → sonnet, the hardest abstraction call → opus; never put every agent on a frontier
model). For the single-agent (small-change) case, give that one agent every dimension's rubric
and have it return one JSON object per dimension. Each agent returns ONLY strict JSON:

```json
{"id": "<dimension>", "verdict": "pass" | "fail" | "blocked", "evidence": "<1-2 concrete sentences citing file:line>"}
```

- `pass` — the change obeys this principle; cite why.
- `fail` — a concrete, fixable violation; the agent MUST cite file:line.
- `blocked` — a genuine abstraction/design ambiguity that is the USER's call, not the
  agent's (only the abstraction-related dimensions may use this).

| id | default model | what the agent judges |
|----|-------|-----------------------|
| `abstraction` | `opus` | The right abstraction; not over- or under-engineered. May return `blocked`. |
| `intent` | `sonnet` | Code that compiles and passes but is probably not what was intended: swapped args, inverted or always-true conditions, copy-paste leftovers, the wrong variable, off-by-one, an error message that does not match its failure. |
| `reuse` | `sonnet` | Law of 3 / no duplicated logic; an existing shape reused where one fits. |
| `extensibility` | `sonnet` | Architectural choices weighed for scale and recorded as an ADR. |
| `registry` | `sonnet` | New concepts checked against `ai_workspace/registry/concepts.toml`; near-matches forwarded. |
| `structure` | `haiku` | Feature-based organization; nesting before a folder sprawls. |
| `file_size` | `haiku` | Files within the limit; long files split by feature, not dumped. |
| `typing` | `haiku` | Strong typing everywhere the language allows; no `any`/`Any`/`interface{}` escape hatches. |
| `comments` | `haiku` | Module blurb, per-function/class docs, procedural body comments; no emojis, no prose. |
| `errors` | `haiku` | No swallowed errors; every error handled or propagated. |
| `naming` | `haiku` | A file with one dominant class/type is named after it; feature-named files (Python, GDScript without `class_name`) need only a name that reveals the feature. |
| `tests` | `haiku` | New non-trivial logic ships with colocated tests. |
| `deps` | `haiku` | Any new/upgraded dependency was version-checked against the network, not memory. |
| `docs_sync` | `haiku` | Docs and module blurbs updated to match the changed behavior. |

## 4. Act on the verdicts

- Any `fail`: fix the cited violations yourself, then re-run this skill from step 1 (the
  fingerprint will have changed, so the gate needs a fresh record anyway).
- Any `blocked`: STOP and present the ambiguity to the user with options, tradeoffs, and
  your recommendation. Write it into the active brief's `## Ambiguities` section as an
  unchecked `- [ ]` item. Do not guess the abstraction. Then seal — the gate records
  `blocked`, which lets you stop and wait for the user rather than plow ahead.
- All `pass`: seal and finish.

## 5. Seal the verdicts

Collect every agent's JSON object into a JSON array and pipe it to `seal`:

```
printf '%s' '[{"id":"reuse",...},{"id":"abstraction",...}, ...]' | swe-harness verify seal
```

Then confirm:

```
swe-harness verify status
```

It must print `pass` (or `blocked` if you are handing an ambiguity back to the user). Only
now may you end the turn — the Stop hook will see the sealed record and let you finish.
