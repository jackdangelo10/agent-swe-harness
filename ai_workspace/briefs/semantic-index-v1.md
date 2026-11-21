# Brief: semantic index v1 - the node layer (`swe-harness graph`)

Status: implemented; verification pending. Design decisions recorded below.
Date: 2026-11-20

## Understanding

First code step of the semantic index (ADR 0006 step 2), on the parser chosen in ADR 0007
(tree-sitter). Parse the active languages and emit a deterministic, generated-from-source graph
the spatial map and NL queries consume. This slice ships the node layer (definitions per file);
import edges are the next increment.

## Scope (this increment)

- A `semantic` module that maps the harness's Language to its tree-sitter grammar for the three
  priority languages (Python, Rust, GDScript) and leaves others unsupported.
- Definition extraction by walking the parse tree and keying on node kind (function_definition /
  function_item -> function; class_definition -> class; struct_item/enum_item/trait_item/mod_item),
  reading each node's `name` field. One tree walk serves all three languages (no fragile
  per-language query strings), confirmed against real parse trees.
- `swe-harness graph [paths]`: build the graph and print versioned JSON
  ({schema_version, files:[{path, language, definitions:[{name, kind, line}]}]}).

## Design decisions (chosen, with rationale)

- tree-sitter core 0.27.2 with tree-sitter-python 0.25.0, tree-sitter-rust 0.24.2,
  tree-sitter-gdscript 6.1.0 - versions probed from crates.io (deps-currency rule) and ABI
  compatibility verified by a smoke test that parses all three. First third-party runtime deps.
- Tree walk keyed on node kind rather than tree-sitter query strings: lower risk (no query
  compilation to get right per grammar) and uniform across languages.
- Node layer first, edges next: an accurate node set now beats crude import edges. Import/path
  resolution per language (preload/use/import) is its own increment, and a wrong edge would
  violate the "factually correct, never hallucinated" goal.
- JSON carries an explicit `schema_version` because ADR 0006 made this export a load-bearing seam.

## Ambiguities

None blocking. Deferred, by design: import edges (next increment); precise cross-file reference
resolution (a later ADR: stack-graphs vs a custom resolver); nesting/containment of definitions
(flat list for now).

## Affected concepts (registry)

New: `SemanticIndex` (the tree-sitter-backed graph builder) and its `SemanticGraph` export -
recorded in concepts.toml.

## Dependencies

tree-sitter, tree-sitter-python, tree-sitter-rust, tree-sitter-gdscript (+ tree-sitter-language,
pulled transitively). The GDScript grammar is community-maintained - a maintenance risk noted in
ADR 0007.
