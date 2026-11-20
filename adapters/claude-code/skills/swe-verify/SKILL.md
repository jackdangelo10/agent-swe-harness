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

## 1. Scope the change

```
swe-harness verify changed
```

`verify changed` lists exactly the files the agent has edited this session — the gate is
scoped to these, not the whole uncommitted tree, so pre-existing dirty files are not your
concern. If it is empty, there is nothing to verify — stop. Otherwise read each listed file
in full, and run `git diff HEAD -- <those files>` for the specific changes, before fanning
out, so your agent prompts carry real context.

## 2. Fan out one agent per principle — on the right model

Spawn ONE verification subagent per dimension below, in parallel — a single message with
one Agent call per dimension. Give each agent: the list of changed files, the diff, and its
dimension's rubric. Tell each agent to read what it needs and return ONLY a strict JSON
object, nothing else:

```json
{"id": "<dimension>", "verdict": "pass" | "fail" | "blocked", "evidence": "<1-2 concrete sentences citing file:line>"}
```

- `pass` — the change obeys this principle; cite why.
- `fail` — a concrete, fixable violation; the agent MUST cite file:line.
- `blocked` — a genuine abstraction/design ambiguity that is the USER's call, not the
  agent's (only the abstraction-related dimensions may use this).

**Spend tokens in proportion to judgment.** Pass the listed `model` to each Agent call.
Most dimensions are a mechanical checklist and run on `haiku`; a few need real reasoning and
run on `sonnet`; only the hardest abstraction call runs on `opus`. Do not put every agent on
a frontier model — that is the waste this harness exists to prevent. If a dimension's
deterministic checker (`swe-harness check`) already passed clean, its agent is confirming,
not hunting, so the cheap model is correct.

| id | model | what the agent judges |
|----|-------|-----------------------|
| `abstraction` | `opus` | The right abstraction; not over- or under-engineered. May return `blocked`. |
| `reuse` | `sonnet` | Law of 3 / no duplicated logic; an existing shape reused where one fits. |
| `extensibility` | `sonnet` | Architectural choices weighed for scale and recorded as an ADR. |
| `registry` | `sonnet` | New concepts checked against `ai_workspace/registry/concepts.toml`; near-matches forwarded. |
| `structure` | `haiku` | Feature-based organization; nesting before a folder sprawls. |
| `file_size` | `haiku` | Files within the limit; long files split by feature, not dumped. |
| `typing` | `haiku` | Strong typing everywhere the language allows; no `any`/`Any`/`interface{}` escape hatches. |
| `comments` | `haiku` | Module blurb, per-function/class docs, procedural body comments; no emojis, no prose. |
| `errors` | `haiku` | No swallowed errors; every error handled or propagated. |
| `naming` | `haiku` | Filenames match their primary symbol; names reveal intent. |
| `tests` | `haiku` | New non-trivial logic ships with colocated tests. |
| `deps` | `haiku` | Any new/upgraded dependency was version-checked against the network, not memory. |
| `docs_sync` | `haiku` | Docs and module blurbs updated to match the changed behavior. |

Cost profile: 9 × `haiku`, 3 × `sonnet`, 1 × `opus` — the mechanical majority stays cheap,
the judgment few get reasoning, the one architectural call gets depth.

## 3. Act on the verdicts

- Any `fail`: fix the cited violations yourself, then re-run this skill from step 1 (the
  fingerprint will have changed, so the gate needs a fresh record anyway).
- Any `blocked`: STOP and present the ambiguity to the user with options, tradeoffs, and
  your recommendation. Write it into the active brief's `## Ambiguities` section as an
  unchecked `- [ ]` item. Do not guess the abstraction. Then seal — the gate records
  `blocked`, which lets you stop and wait for the user rather than plow ahead.
- All `pass`: seal and finish.

## 4. Seal the verdicts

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
