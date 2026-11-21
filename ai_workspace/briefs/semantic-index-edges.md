# Brief: semantic index - import edges

Status: implemented; verification pending.
Date: 2026-11-20

## Understanding

Extends the semantic index (node layer already shipped) with import edges, turning the node list
into a real graph that feeds the Atlas map's architecture altitude with live data.

## Scope

- New `src/semantic/imports.rs`: resolve each file's imports to edges toward the repo files they
  reference, per language:
  - Rust: a bodiless `mod foo;` -> the module file (sibling `foo.rs`, `foo/mod.rs`, or nested
    under the importer's stem dir). Inline `mod foo { .. }` references no file.
  - Python: `import a.b` / `from a.b import x` resolved by path-suffix match; relative
    `from .pkg import x` / `from . import name` resolved against the importer's package by dot level.
  - GDScript: `preload(...)` / `load(...)` calls and `extends "res://..."` -> the script file.
- `graph.rs` gains an `Edge { from, to, kind }` type and an `edges` field on `SemanticGraph`;
  `build` constructs a file index and collects edges.

## Design decisions

- Accuracy over completeness: an edge is emitted only when its target resolves to a file present
  in the scan. A reference that cannot be resolved produces no edge, never an invented one - this
  upholds the "factually correct, never hallucinated" goal.
- Edge `kind` records the reference form (import / mod / preload / extends) for the map's legend.
- Rust `use` paths and precise cross-file reference/call resolution remain deferred (ADR 0007:
  stack-graphs vs a custom resolver). `mod` gives the reliable file-level module tree now.

## Ambiguities

None blocking. Known v1 limits: Python resolution is path-heuristic (no sys.path/package config);
Rust `use` edges are not emitted; nested-module `mod` paths resolve only in common layouts (an
unresolved one is simply omitted, never wrong).

## Affected concepts

Extends `SemanticIndex` / `SemanticGraph` (edges added); no new concept.

## Dependencies

None new; uses the tree-sitter stack from the node-layer increment.
