---
name: swe-verify
description: Run the harness verification gate before finishing any task that changed code. The harness spawns one agent per engineering principle, seals an attested record, and the Stop gate blocks finishing until it passes.
---

# swe-verify - the verification gate

The harness verifies the change itself. You do not fan out agents by hand or paste verdicts: the
strict gate honors only an **attested** record, which only `swe-harness verify run` produces.

## Run it

```
swe-harness verify run
```

This spawns one headless verification agent per dimension (rubrics from
`rules/verify_dimensions.toml`) over the current change set, each in an isolated sandbox, parses
their verdicts, and seals an attested record. It sizes the fan-out to the change (one combined
agent for a small change, one per dimension for a large one) and auto-passes the dimensions the
deterministic `swe-harness check` already proves. It prints the overall verdict and every
non-passing dimension with its evidence.

## Act on the outcome

- **Pass** - the gate is sealed; you may finish.
- **Fail** - fix each cited violation, then run `swe-harness verify run` again (the fix is a new
  change set, so it must be re-judged and re-sealed).
- **Blocked** - a dimension returned a user-call ambiguity. Present it to the user with options,
  tradeoffs, and your recommendation, write it into the active brief's `## Ambiguities` section as
  an unchecked `- [ ]` item, and do not guess. The sealed `blocked` record lets you stop and wait.

## Requirements and notes

- `claude` must be on PATH and authenticated; `verify run` spawns it per dimension, so each run
  spends API tokens. This is the cost of the strict gate (see ADR 0009).
- A notes/docs/config-only change is source-free, so the gate reads clean and no swarm runs.
- Tune the fan-out and per-dimension models in `[verify]` / `[verify.models]` of
  `harness.config.toml`; edit the rubrics in `rules/verify_dimensions.toml`.
