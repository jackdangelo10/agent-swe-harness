# ADR-0002: Commit durable ai_workspace records, keep transient work local

Date: 2026-11-20
Status: accepted

## Context

`ai_workspace/` holds the agent's scratch and memory. The original `.gitignore` ignored
the entire directory as "local only, never committed." But two of its contents — the
concept registry and the ADR log — are durable project knowledge. The registry only
fights reimplementation drift if a fresh agent on a clone actually has it, and ADRs are
the decision history. Ignoring the whole directory throws both away. Committing the whole
directory drags transient scratch and brainstorming noise into git history, which is the
reason the directory exists in the first place.

## Options considered

- **Commit durable, ignore transient (chosen)** — split the directory: `adr/`, `briefs/`,
  and `registry/` are committed; `scratch/` and `history/` are gitignored. The records
  travel with the repo; the noise stays local.
- **Durable records outside ai_workspace** — move `adr/` and `registry/` to a committed
  dir like `docs/`, leaving `ai_workspace/` fully local. Clean, but splits the agent's
  memory across two locations and contradicts the single-workspace model.
- **Commit everything** — simplest `.gitignore`, but transient scratch pollutes history.

## Decision

Keep one `ai_workspace/` directory and make `.gitignore` granular: ignore only
`ai_workspace/scratch/` and `ai_workspace/history/`; commit everything else.

## Consequences

A clone carries the concept registry, the ADR log, and the task briefs, so the next agent
inherits the abstraction map and the rationale. Transient brainstorming and generated
assets never enter git. The cost is a `.gitignore` that lists subdirectories rather than
the parent, which the `ai_workspace/README.md` table documents so the split is legible.
