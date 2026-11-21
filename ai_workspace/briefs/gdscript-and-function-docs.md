# Brief: GDScript module-blurb fix, function_docs check, baseline guidance

Status: implementing. Date: 2026-11-21. From real-repo install feedback (a GDScript project).

## Understanding

Installing on a real GDScript repo surfaced gaps. Verified against the code:
- `module_blurb` flags every idiomatic `.gd` file: it requires the first non-blank line to be a
  comment, but GDScript opens with `class_name`/`extends`/`@tool`/annotations/`preload` consts. Bug.
- Nine rules are declared `surface = "edit"` block/flag in rules.toml but have no deterministic
  check (`function_docs`, `body_comments`, `filename_symbol`, `dead_code`, `feature_boundaries`,
  `magic_values`, `docstring_sync`, `tests_for_logic`, `typing`) - only the swarm judges them, so
  `swe-harness check` under-enforces what the compiled docs claim. `function_docs` is the most
  valuable and most mechanizable; the blast radius on this repo is 0 once modules and tests are
  exempted (all 28 undocumented non-module defs are `#[cfg(test)]` test functions).
- `init` does NOT create a baseline (feedback premise was wrong), but baselining before `[files]`
  and tiers are set freezes findings from generated files - worth a one-line note.

## Scope

1. `module_blurb`: allow a GDScript preamble (`class_name`/`extends`/`@...`/`const ... preload`)
   before the blurb, so a `.gd` is flagged only when it truly has no blurb comment.
2. `function_docs` (new deterministic check): every function and class carries a doc in the
   language's convention. Exemptions: module declarations (covered by `module_blurb`), test
   functions (Rust `#[cfg(test)]`/`#[test]`, Python/GDScript `test_*`/`*_test`), GDScript
   `_`-prefixed (engine callbacks + private), and annotations/attributes between the doc and the
   item. Python docs are the first-statement docstring (inside the body), not a line above.
3. Docs: note in `init` output / README to set config before `baseline update`.

## Design decisions

- `function_docs` parses with tree-sitter (reusing `semantic::tree_sitter_language`) and tracks
  test-module context, which the flat definition list cannot express; it does not reuse
  `extract::definitions_in` for that reason.
- Keep tier = block per rules.toml, relying on exemptions + the baseline for legacy repos, since a
  block check that false-positives would reject commits.

## Ambiguities

- The other eight unimplemented rules (`typing` needs the language's type checker; `magic_values`,
  `dead_code`, `docstring_sync`, `body_comments`, `feature_boundaries`, `tests_for_logic`,
  `filename_symbol`) stay swarm-judged for now - mechanizing them well is contextual. Not blocking;
  `function_docs` is the one being made deterministic. `filename_symbol` is a feasible follow-up.

## Dependencies

None new. `function_docs` reuses the tree-sitter grammars already pinned.
