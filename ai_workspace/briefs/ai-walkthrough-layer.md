# Brief: AI walkthrough layer - prose explanations tethered to ground truth

Status: implemented.
Date: 2026-11-20

## Understanding

The last piece of the user's original asks: natural-language explanations of the codebase ("how
does X system work"), pinned to real constructs, with every claim linking to the code it
describes. ADR 0006 keeps ground truth (the semantic index) and AI inference (the prose) as
separate pipelines. The harness's job is NOT to write the prose - an agent (Claude) does that -
but to keep it honest: validate that a walkthrough references only real constructs, and flag it
when the code moves (the "never out of date" guarantee for the overlay).

## Scope (this increment)

- A walkthrough JSON format (versioned): `{ title, summary, steps: [{ heading, prose, refs:
  [{ file, symbol?, line? }] }] }`. Each ref points at a construct in the semantic graph.
- `swe-harness explain <walkthrough.json>`: build the semantic graph of the repo and
  validate every ref - the file must be a scanned file, a named symbol must be a definition in
  that file, and a given line must match the symbol's definition line (stale detection). Reports
  unresolved/stale refs and exits non-zero when any fail, so it can gate or run in CI.
- A real sample walkthrough for this repo, validated green, to demonstrate the pipeline.

## Design decisions

- The harness validates refs against the deterministic graph; it never generates prose. This is
  the ground-truth / AI-overlay separation made enforceable: an AI claim that cites a construct
  is checkable, and a stale citation (symbol moved or removed) is caught.
- Lives in src/semantic/explain.rs (consumes the graph) with a new `explain` command, dispatched
  like `graph`. No new src/commands/ file (that dir is at its sibling limit).
- Reuses build_graph; no new parsing.

## Ambiguities

None blocking. Deferred: the agent-side generation (a skill that writes a walkthrough from the
graph + source) and the map rendering of walkthroughs as an overlay - both follow once the format
and validator exist.

## Dependencies

None new (serde_json already present).
