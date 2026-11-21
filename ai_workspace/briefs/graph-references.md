# Brief: move symbol reference resolution into `swe-harness graph`

Status: implementing. Date: 2026-11-20. Follows ADR 0007 (tree-sitter), ADR 0008 (no stack-graphs).

## Understanding

The reference explorer (the Atlas focus graph) needs symbol-to-symbol reference edges - "this
definition uses that one", the links VS Code follows on Cmd+click - plus each symbol's doc comment
for its explanation. These were prototyped in a scratchpad Python script (build_refs.py) reading the
graph + source. Per the project's own thesis, ground truth belongs in the Rust index, not a script.
This moves reference resolution (and the doc/blurb text the map renders) into `swe-harness graph`.

## Scope

- `src/semantic/references.rs` (new): resolve each definition's identifier uses to a defining
  symbol - same file first, then an imported file, then a globally unique match - producing
  `Reference { from_file, from_symbol, to_file, to_symbol }` edges. Name-based, import-scoped,
  deliberately not type-resolved (ADR 0008).
- `src/semantic/extract.rs`: add `identifier_uses` (line-attributed identifier/type_identifier
  occurrences) and doc extraction (`///`/`##` member docs above a definition; `//!` Rust module
  blurb only, so a member doc on the first item is never misread as the file blurb).
- `src/semantic/graph.rs`: `Definition.doc`, `FileNode.blurb`, `SemanticGraph.references`; schema
  v3 -> v4; wire `build`.
- Retire build_refs.py + sources.json; point the Atlas at the Rust `graph.json` (schema v4).

## Design decisions

- Resolution is name-based and import-scoped, matching `annotate_symbols` and honoring ADR 0008
  (no scope-aware binding). Identifier uses come from tree-sitter `identifier`/`type_identifier`
  nodes (not a text regex), so comments and string contents do not create phantom references -
  strictly more accurate than the Python prototype.
- A use is attributed to the definition with the greatest line <= the use's line (nested defs own
  their own uses). Self-references (name == owner) are dropped; a short stop-list of keywords and
  primitives is skipped.
- References are always computed (no flag): they are part of the ground-truth graph, like imports.

## Ambiguities

None blocking. Documented limitations, not guesses:
- Noise: a local binding whose name collides with a symbol (e.g. a closure param `glob`) can yield
  a false edge. Eliminating it needs scope-aware binding, which ADR 0008 defers.
- Doc extraction covers `///`/`##` (Rust, GDScript); Python docstrings (first string inside the
  body) are not yet read - the repo is Rust, so no symbol is affected today. Tracked as follow-up.

## Dependencies

None new. Reuses tree-sitter and the existing import edges for scoping.
