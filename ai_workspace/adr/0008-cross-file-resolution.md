# ADR 0008: Cross-file resolution - a custom resolver over our own data, not stack-graphs (yet)

Date: 2026-11-20
Status: Accepted. Symbol index and import-scoped usage edges landed with this ADR; symbol-to-symbol
reference edges (the next increment of Option 2) landed 2026-11-20 - see Sequencing.

## Context

The semantic index has accurate file nodes (definitions) and import edges. The next depth is
cross-file *reference* resolution: where a construct is defined and where it is used ("where is X
defined", "who uses GameState"). ADR 0007 named stack-graphs as the candidate for this. The
priority languages are Python, Rust, and GDScript.

## Research (network, per the deps-currency rule)

stack-graphs (`tree-sitter-stack-graphs`, core 0.10.0) resolves names by per-language `.tsg`
construction rules. Published language rule crates exist only for **TypeScript, Python,
JavaScript, Java** (and a 0.0.1 Ruby). There is **no `tree-sitter-stack-graphs-rust` and no
GDScript** rule set. Supporting a new language means authoring a full `.tsg` rule file for its
name-binding semantics - a substantial, specialized effort. GDScript is additionally dynamically
typed (its own LSP "can't infer all variable types"), so precise resolution there is inherently
limited.

## Options

1. Adopt stack-graphs now. Precise Python resolution out of the box, but Rust and GDScript each
   need hand-written `.tsg` rules - a large effort for 2 of 3 priority languages, GDScript with a
   low precision ceiling. A heavy dependency serving one third of the target.
2. A custom resolver built on our existing accurate data (definitions + import edges). A symbol
   index first (100% accurate - definitions are facts); then import-scoped usage resolution (a
   reference in file B binds to a definition in file A only when B actually imports A, excluding
   symbols B defines itself). Uniform across all three languages, incremental, no heavy dependency.
   Less precise than full scope-aware resolution (no shadowing/local-scope reasoning).
3. Global name-based resolution. Trivial but imprecise (name collisions), which violates the
   "factually correct, never hallucinated" goal.

## Decision

Option 2. Build cross-file resolution on our own deterministic data rather than adopt stack-graphs,
because stack-graphs does not cover two of the three priority languages and authoring `.tsg` rules
for Rust and GDScript is disproportionate to the value.

Sequencing:
- Done: a symbol index (`swe-harness graph --symbols`) - every definition keyed by name, with its
  file/kind/line. Fully accurate; directly answers "where is X defined" and flags ambiguous names.
- Done: import-scoped usage edges - each import edge carries the `symbols` of the target that the
  importing file references, gated by the real import edge and excluding the importer's own
  definitions (so a local name does not masquerade as a use of the imported one). Heuristic
  (import-scoped, not scope-aware), and labeled as such on the Edge field.
- Done: symbol-to-symbol reference edges (`SemanticGraph.references`). For each definition, its
  identifier uses (tree-sitter `identifier`/`type_identifier` nodes, attributed to the definition
  with the greatest line <= the use) are resolved to a defining symbol - same file, then an
  imported file, then a globally unique match - yielding `from_symbol -> to_symbol` edges. This is
  the Cmd+click reference graph the spatial map navigates. Name- and import-scoped, not scope-aware:
  a local binding colliding with a symbol name can still produce a false edge (documented, bounded
  by the same limitation as the usage edges). The graph also carries each definition's doc comment
  and each file's module blurb, so explanations are source-derived, not inferred.
- Revisit stack-graphs later, as a hybrid, only if precise scope-aware resolution becomes
  necessary: stack-graphs for the languages it supports (Python/TS), the custom resolver for Rust
  and GDScript. Recorded here so the option is not lost.

## Consequences

- No heavy new dependency; resolution reuses the tree-sitter stack already in place.
- Resolution precision is bounded (name- and import-scoped, not scope-aware). This is stated
  wherever usage edges are emitted, so a consumer never mistakes a heuristic for a proven binding.
- The symbol index is immediately useful for navigation and is a prerequisite for any later
  resolver, stack-graphs or custom.
