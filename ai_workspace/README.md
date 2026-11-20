# ai_workspace/

The agent's scratch and memory. All transient agent output belongs here — never in
source directories, `docs/`, or the repo root.

## What goes where

| Subdir | Committed? | Holds |
|--------|-----------|-------|
| `adr/` | yes | Architecture Decision Records: one file per non-trivial architectural choice, with the options and tradeoffs considered. |
| `briefs/` | yes | One brief per task: the plan-time record of understanding, open ambiguities, options, chosen approach, affected concepts, and dependencies. |
| `registry/` | yes | `concepts.toml` — the living index of the repo's core abstractions and where each lives. |
| `scratch/` | no (gitignored) | Brainstorming, art packs, screenshots, throwaway notes. Safe to delete at any time. |
| `history/` | no (gitignored) | Task handoffs and inter-agent records. |

Durable records are committed so a fresh clone keeps the decision history and the concept
map — the registry only fights drift if the next agent actually has it. Transient work is
local-only so it never bloats the repository or its history.

## How an agent uses this directory

1. **Before implementing**, open a brief in `briefs/` from `briefs/_template.md`. Record
   the understanding, and list every ambiguity. Implementation stays blocked while the
   *Ambiguities* section is non-empty — forward those questions to the user.
2. **Before inventing** a class, type, or paradigm, consult `registry/concepts.toml`.
   Exact match → reuse. Clear gap → new concept. Near-match → ambiguous, ask the user.
3. **On an architectural choice**, write an ADR in `adr/` from `adr/0000-template.md`,
   capturing the options and their tradeoffs.
4. **For everything transient** — scratch thinking, generated assets, handoff notes — use
   `scratch/` or `history/`, not the repo proper.

Numbering: ADRs are zero-padded and sequential (`0001-...`, `0002-...`). Briefs are dated
(`YYYY-MM-DD-<slug>.md`).
