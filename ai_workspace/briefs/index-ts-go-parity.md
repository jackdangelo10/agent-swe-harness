# Brief: TypeScript/JS and Go parity in the semantic index

Status: implementing. Date: 2026-11-20. Extends ADR 0007 (tree-sitter grammars), ADR 0008 (resolver).

## Understanding

TS/JS and Go are recognized by `Language::from_path` and the deterministic checks, but are absent
from the semantic index (`swe-harness graph`): no definitions, imports, references, docs, or blurb,
so the map/explorer is blank for them. Parity "to the Rust/Python/GDScript point" is therefore
mostly an index gap - the check layer already meets the Rust/GDScript baseline for both (TS even
exceeds it with swallowed-errors + import-cycle checks). Goal: bring TS/JS and Go to full index
parity, and (for true all-five parity) give Go the swallowed-errors + import-cycle checks.

## Scope (verified increments)

1. Grammars + definitions + docs + blurb: add `tree-sitter-go` and `tree-sitter-typescript`; wire
   `tree_sitter_language`; map TS/Go definition node-kinds in `extract`; extend `identifier_uses`,
   `doc_above`, and `module_blurb` for TS (`/** */`, `//`) and Go (`//`). Parse/definition/doc tests.
2. Imports + references: TS (`import`/`require`) and Go (`import`) file-edge resolvers in
   `semantic/imports.rs` (references then resolve generically); the file-level import-cycle check
   (`check/imports.rs`) gains a Go resolver (TS already present).
3. Go swallowed-errors (`if err != nil {}` / `_ = f()` discards) to match Python/TS.

## Design decisions

- One grammar for all of `Language::TypeScript`: use `tree-sitter-typescript`'s TSX language for
  `.ts/.tsx/.js/.jsx/.mjs/.cjs`. TSX is a superset that parses plain TS and JS (incl. JSX), so a
  single grammar covers the coarse enum without a separate `tree-sitter-javascript` dependency.
- Doc conventions: TS doc is a `/** */` JSDoc block or a leading `//` run above the item; Go doc is
  the leading `//` run directly above. `module_blurb` stays Rust `//!`-only, so TS/Go files get no
  file blurb (matching "no distinct module-doc syntax" - their symbol docs still resolve).

## Ambiguities

- ABI: whether `tree-sitter-typescript` 0.23.2 / `tree-sitter-go` 0.25.0 load under core 0.27.2.
  Resolved by a build+parse smoke test before the extraction work (rust 0.24.2 already loads, so
  0.23-0.25 grammars are expected to). If 0.23.2 TS fails ABI, fall back to the newest loading tag.
- A leading `//` run as a Go/TS doc is a heuristic (any comment qualifies); acceptable, and noted
  where emitted, consistent with the name-/import-scoped reference caveat (ADR 0008).

## Dependencies

New (version-checked on crates.io 2026-11-20): `tree-sitter-go = "0.25.0"`,
`tree-sitter-typescript = "0.23.2"`. No separate JS grammar.
