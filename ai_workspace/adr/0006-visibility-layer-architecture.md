# ADR 0006: Visibility layer - one deterministic semantic index, layered consumers

Date: 2026-11-20
Status: Accepted (sequencing and surfaces chosen; parser technology deferred to a follow-up ADR)

## Context

Agent-generated code increasingly ships without a human reading all of it. The harness should
make such code *visible*: let an engineer see how code flows, correct it, and pull up any part
with natural language ("this went wrong, show me", "how does X work"). Alongside this: secret/
gitignore hygiene, testing-structure guidance, and bug hunts that include intent divergence
(code that runs but is probably not what was meant). Inspiration is etchpad, which renders a
deterministic blueprint from source (defs/refs/deps) with an AI overlay layered on top.

The harness already computes a shallow version of this: an import graph (`import_cycles`),
symbol-per-file knowledge (`filename_symbol`), and structure. The gap is depth: current checks
are line/regex level; a spatial map and sharper AI features need parser-backed defs/refs.

## Decision

1. One repo, layered, with a hard internal seam. A deterministic semantic index is the ground
   truth; an AI overlay and the surfaces (CLI, local web map) are consumers. The seam is a
   stable JSON graph export, mirroring etchpad's split of procedural and AI pipelines. This
   keeps the option to extract the map into its own product later without paying that cost now.

2. Build order: quick wins first, index second, map third.
   - Quick wins (reuse the existing check/guard/verify architecture): secret/gitignore hygiene;
     a configurable test-layout policy; an `intent` verify dimension for intent-divergence.
   - Semantic index: parser-backed defs/refs/deps/call-graph, one language to start, exported
     as JSON via a `swe-harness graph` command.
   - Spatial map: a renderer over the exported graph.

3. Map surface: a standalone local web app served by the harness (`swe-harness map`). The
   harness is CLI-first; a web app avoids VSCode webview constraints and iterates faster. A
   VSCode extension can later embed the same local bundle in a webview with near-zero rework.

4. Parser technology (tree-sitter grammars vs an LSP/rust-analyzer client) is deferred to a
   follow-up ADR, subject to the "verify library versions against the network" rule. The index
   must be parser-backed, not regex.

## Options considered

- Sequencing: index-first (foundation, but the biggest risk taken first with no shipped value);
  quick-wins-first (chosen - value in weeks, buys design time for the index); map-vertical-slice
  (validates product feel early, but throwaway work and still needs the index).
- Map surface: web app (chosen); VSCode extension (tighter editor integration, but API
  constraints and packaging tax paid before the UI is known); decide-later (defers a choice that
  mainly affects the renderer, not the model).
- Repo shape: one repo layered (chosen); separate visualization product (cleaner boundary, more
  coordination overhead; the JSON seam preserves this as a later option).

## Consequences

- Near-term work lands on the existing architecture and is independently useful even if the map
  slips. The intent-divergence dimension most directly answers "agent code nobody reads".
- The JSON graph export becomes a load-bearing contract; it needs versioning and tests.
- A parser dependency and a front-end stack are each new, each warranting an ADR and a concept
  registry pass before introduction.
