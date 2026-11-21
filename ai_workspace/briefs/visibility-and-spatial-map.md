# Brief: code visibility, spatial map, and intent-aware checks

Status: RESOLVED - the user delegated the three decisions; recorded in ADR 0006.
Date: 2026-11-20

## Resolution (ADR 0006)

- Sequencing: quick wins first (gitignore/secret hygiene, test-layout policy, `intent` verify
  dimension), then the parser-backed semantic index, then the spatial map.
- Map surface: standalone local web app served by the harness; VSCode webview can embed it later.
- Repo shape: one repo, layered, with a stable JSON graph export as the internal seam.
- Deferred: parser technology (tree-sitter vs LSP) to a follow-up ADR.

First increment (proposed): secret/gitignore hygiene + the `intent` verify dimension.

## Understanding

The harness today is a CLI + Claude Code hooks that enforce engineering principles and
dedicate verification agents to a change. The user wants to extend it toward *visibility*:
so much code is now agent-generated and not fully read by a human that the engineer needs to
*see* how code flows, correct it, and pull up any part with natural language ("this went
wrong, show me what happened here", "how does X system work"). Inspiration: etchpad - a
spatial code editor that renders a deterministic blueprint from source (defs/refs/deps), with
an AI overlay (walkthroughs, explanations) layered cleanly on top of the ground-truth map.

Four strands requested:
1. A visual flow view of the codebase (delivery surface TBD - VSCode extension vs other).
2. Testing guidance: which test types (unit/integration/e2e), how the test tree is structured.
3. Secret/gitignore hygiene: ensure `.env` and similar are always ignored (and not tracked).
4. Bug/error hunts, including intent-divergence: code that runs but is probably not what was
   intended.

## Unifying thesis (proposed)

Build one deterministic *semantic index* (defs, refs, deps, call-graph) as the harness core.
The spatial map, the natural-language queries, the intent-aware bug hunts, and even the
existing checks all become consumers of that single model. This mirrors etchpad's separation:
a procedural ground-truth pipeline below, an AI overlay above. The harness already computes a
partial version of this (import graph for `import_cycles`, symbol-per-file for
`filename_symbol`, structure). The gap is depth: current checks are largely line/regex level;
a real map needs parser-backed defs/refs (tree-sitter or LSP), which is a significant build.

## The four strands mapped to existing architecture

- Secret/gitignore hygiene (3): near-term. Generalize the existing PreToolUse guard (already
  blocks committing a `.pem`) into a standing check: a required ignore set is present in
  `.gitignore`, and no sensitive-pattern file is tracked. Fits `check`/`guard` + config DSL.
- Testing guidance (2): near-term. Extend `tests_for_logic` and the DSL with a configurable
  test-layout policy (unit colocated, integration in `tests/`, e2e in `e2e/`) and a check that
  new logic ships the right kind of test in the right place. Plan-time guidance can recommend
  test types for a change.
- Intent-divergence bug hunt (4): near-term. A new `swe-verify` dimension / agent that judges
  the diff for "works but probably wrong": swapped arguments, always-true/false conditions,
  copy-paste leftovers, off-by-one, a variable that shadows the intended one. Pure AI-judgment,
  fits the swarm. Most direct answer to "agents write code nobody reads".
- Spatial map (1): big build. Needs the real semantic index + a rendering surface. Downstream
  of the index decision.

## Options and sequencing

- A. Semantic index first: build the deterministic defs/refs/deps/call-graph core (one
  language to start - Rust via syn/tree-sitter). Biggest, but the shared foundation for map +
  NL queries + intent hunts. Export as JSON (`swe-harness graph`).
- B. Quick wins first: ship gitignore hygiene, testing-layout checks, and the intent-divergence
  verify dimension on the existing architecture; defer the map.
- C. Map vertical slice: thin end-to-end (minimal index for one language -> a visual render) to
  validate the product feel before the heavy investment.

## Open ambiguities (forwarded to the user)

1. Starting point / sequencing: A (semantic index first), B (quick wins first), or C (map
   vertical slice)?
2. Map delivery surface: standalone local web app served by the harness, a VSCode extension
   webview, or decide later (renderer is downstream of the model)?
3. Project structure: one repo layered (harness grows semantic + AI + visual layers, separated
   internally) vs a separate visualization product consuming the harness's model as an API.

Open secondary questions (not blocking the above): parser technology (tree-sitter vs
LSP/rust-analyzer); how far intent-divergence detection should go before it is noise; whether
the test-layout policy is enforced (tier) or advisory.

## Affected concepts (to reconcile with ai_workspace/registry/concepts.toml before building)

Likely new: a `SemanticIndex` / construct-and-reference graph; a `GraphExport` format; a new
verify dimension `intent`; a `gitignore`/secret-hygiene check; a test-layout policy. Each must
be checked against the concept registry (exact match -> reuse; near-match -> forward) before
introduction.

## Dependencies

- A real index implies a parser dependency (tree-sitter grammars or an LSP client) - subject to
  the "verify library versions against the network" rule and an ADR on the choice.
- The map renderer implies a front-end stack (web or VSCode) - a second ADR.
