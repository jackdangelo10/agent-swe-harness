# ADR 0007: Parser substrate for the semantic index - tree-sitter

Date: 2026-11-20
Status: Accepted (follow-up to ADR 0006, which deferred this choice). The three priority grammars
landed with this ADR; extended 2026-11-21 to TypeScript/JavaScript (`tree-sitter-typescript` 0.23.2,
TSX language for the whole TS/JS family) and Go (`tree-sitter-go` 0.25.0), so the index now covers
five languages - all ABI-verified against core 0.27.2 by the parse smoke test.

## Context

ADR 0006 chose to build one deterministic semantic index (defs/refs/deps) as the core that the
spatial map, NL queries, and intent hunts consume, and deferred the parser technology to this
ADR. The user set the priority languages: Python, Rust, and GDScript (a Godot project is the
first real target). The index must be a deterministic blueprint generated from source -
"factually correct, never out of date" - which rules out anything env-dependent.

The harness today parses imports only for TypeScript/Python (cycle detection) and does not parse
Rust/Go module graphs or any function-level structure. A real map needs parser-backed defs/refs.

## Options

1. tree-sitter (embedded grammars). Pure-Rust runtime (`tree-sitter` crate) plus a grammar crate
   per language. Produces concrete syntax trees; definitions and structure are extracted with
   tree-sitter queries. No external process, offline, deterministic, fast, incremental.
   - Pinned (crates.io, all aged well beyond two weeks): core `tree-sitter` 0.27.2,
     `tree-sitter-python` 0.25.0, `tree-sitter-rust` 0.24.2, `tree-sitter-gdscript` 6.1.0, all
     sharing `tree-sitter-language` 0.1.9. GDScript's grammar is community-maintained (used by
     nvim-treesitter and Zed), not official Godot. ABI compatibility of the three grammars with
     core 0.27.2 is verified by a smoke test that parses all three.
   - Limitation: syntax only. Cross-file name resolution (resolving a call to its exact
     definition in another file) is not provided; it is built on top.

2. Language Server Protocol (rust-analyzer, pyright/pylsp, Godot's GDScript LSP). Precise
   semantics out of the box (textDocument/references, definition, call hierarchy, documentSymbol).
   - Cost: drive N language servers over JSON-RPC, each needing its toolchain installed; slow;
     env-dependent, so not a deterministic artifact.
   - GDScript is the dealbreaker: its language server lives inside the Godot editor (connect on
     127.0.0.1:6005, or headless-launch Godot). The project must be open in Godot, and the
     official docs flag direct LSP access as deprecated and risky. GDScript is also dynamically
     typed, so even the LSP "can't infer all variable types" - the precision advantage is
     partly illusory for the top-priority language.

3. tree-sitter + stack-graphs. tree-sitter for parsing, plus GitHub's `stack-graphs` /
   `tree-sitter-stack-graphs` (0.14.1 / 0.10.0) for precise, incremental cross-file name
   resolution via per-language construction rules (a TSG DSL). This is how GitHub's precise code
   nav works. More authoring effort (rules per language), but deterministic and offline.

## Decision

Adopt tree-sitter as the parser substrate (option 1), with stack-graphs (option 3) named as the
future augmentation when precise cross-file references are needed.

Rationale:
- Deterministic, offline, generated-from-source - matches the ADR 0006 vision; LSP does not.
- All three priority languages have embeddable Rust-binding grammars. GDScript decides it: a
  tree-sitter grammar is a crate we link, whereas the GDScript LSP needs a running Godot editor.
- One uniform embedding model across languages (the "universal abstraction across languages"
  goal), rather than one bespoke LSP client per language.

Scope by tier (what tree-sitter gives at each altitude):
- Module altitude: definitions per file (functions, classes/types, methods) via queries, and
  module/file edges from imports (`import`/`use`/`preload`/`load`). This replaces and generalizes
  today's TS/Python-only import analysis across Python, Rust, and GDScript.
- Intra-file call edges: approximate, from name references within a file - enough for the map's
  construct altitude.
- Precise cross-file references/call graph: deferred to a stack-graphs phase (write TSG rules per
  language) or a custom resolver. The map's architecture and definition altitudes do not need it.

## Consequences

- New dependencies: `tree-sitter` core plus `tree-sitter-python`, `tree-sitter-rust`,
  `tree-sitter-gdscript`. Grammar crates pin a specific core version (the GDScript grammar
  dev-deps tree-sitter 0.24.6 via the `tree-sitter-language` shim), so the core version is pinned
  to what all three grammars accept - verified at integration per the deps-currency rule, skipping
  any release under two weeks old. This is the harness's first third-party runtime dependency; the
  dependency-free glob matcher and checks are unaffected.
- The GDScript grammar is community-maintained, not official Godot - a maintenance risk to watch.
- First code step (next increment): a `semantic` module that parses the active languages with
  tree-sitter and emits a defs + import-edges graph, exported as versioned JSON via
  `swe-harness graph` - the stable seam from ADR 0006 and the real data behind the Atlas map's
  architecture altitude. The JSON schema is load-bearing and gets a version field and tests.
- A later ADR will decide whether precise cross-file resolution uses stack-graphs or a custom
  resolver, once the module/def graph is in use.
