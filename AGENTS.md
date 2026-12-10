<!--
  GENERATED FILE - do not edit by hand.
  Compiled from rules/rules.toml by `swe-harness rules compile`.
  Edit the rule in rules/rules.toml and recompile; hand edits are overwritten.
-->

# Engineering rules

These rules are enforced by the harness, not merely suggested. Each has a **tier**:

- **block** - a violation rejects the edit or commit.
- **flag** - a violation is logged and passes only with a recorded justification.
- **judgment** - no mechanical check; a reviewer judges it and forwards uncertainty to the user.
- **advisory** - pure guidance; never checked, never blocks.

Tiers and thresholds for this repo are set in `harness.config.toml`.

## Workspace protocol

All transient output - plans, notes, brainstorming, handoffs, generated assets - lives
under `ai_workspace/`, never in source, `docs/`, or the repo root.

- Before implementing, open a brief in `ai_workspace/briefs/`. List every ambiguity, and
  do not write implementation code while a brief has open ambiguities - forward those
  questions to the user with options and tradeoffs.
- Before inventing a class, type, or paradigm, consult
  `ai_workspace/registry/concepts.toml`. Exact match -> reuse. Clear gap -> new concept.
  Near-match -> ambiguous; ask the user, do not guess.
- On an architectural choice, write an ADR in `ai_workspace/adr/` with the options and
  tradeoffs considered.

## Edit-time rules (the artifact)

- **No emojis in code or comments** - *block* - Source files contain no emoji or decorative Unicode symbols, in code or in comments.
- **Module blurb at the top of every file** - *block* - Every source file opens with a concise blurb stating what the module does.
- **Every function and class is documented** - *block* - Each function and class carries a concise doc in the language's convention (TSDoc, Python docstring, Rust ///, Go doc comment, GDScript ## or #). A method overriding a base class's method inherits the base's doc; tests and GDScript `_`-prefixed callbacks are exempt. The check verifies a doc is present; its quality is reviewer-judged.
- **Procedural body comments** - *flag* - Inside function bodies, one-line or same-line comments give a step-by-step procedural walkthrough of what the code does. Concise and functional, never prose. *(reviewer-judged; no mechanical check)*
- **Consider splitting long files** - *flag* - A file over the configured line limit (default 500) must be reconsidered for splitting into modules or subfolders by feature.
- **Nest by feature before a folder sprawls** - *flag* - A directory that reaches the configured sibling limit (default 12) must be reconsidered for nesting into feature subfolders (items/ becomes items/weapons/, items/food/).
- **Filename matches its primary symbol** - *block* - A file that declares one dominant public class or type is named after it, in the language's casing convention (a TypeScript class, a Rust type, a GDScript file with a class_name). Files named by feature with no single declared symbol - a Python module, a GDScript file without class_name - are exempt: they need only a name that reveals the feature, not a matching symbol.
- **Transient work lives in ai_workspace/** - *block* - Plans, notes, brainstorming, handoff records, and any other transient agent output are written under ai_workspace/, never in source directories, docs/, or the repo root.
- **Reuse over reimplementation (law of 3)** - *flag* - Duplicated logic above the configured token threshold is flagged. On the third occurrence of a shape, extract it; before that, judge whether an abstraction is warranted.
- **No swallowed errors** - *block* - Errors are handled or propagated, never silently swallowed. No bare except, empty catch, or discarded error return.
- **Keep private members private** - *flag* - A GDScript file does not reach another object's `_`-prefixed private members: no `other._method()`, no `other._field`, and no `other.call("_method")`. Own-object access (bare `_foo()`, `self._foo()`, `super._foo()`) is fine.
- **Remove on replace** - *flag* - Replaced or orphaned code is deleted in the same change, not left beside its replacement. *(reviewer-judged; no mechanical check)*
- **No import cycles** - *block* - The module import graph is acyclic.
- **Import the public interface, not internals** - *flag* - A feature imports another feature only through its declared public interface, not its internal files. *(reviewer-judged; no mechanical check)*
- **No magic numbers or strings** - *flag* - Literal numbers and strings with meaning are named constants with a single canonical definition, not scattered inline. *(reviewer-judged; no mechanical check)*
- **Docs track behavior** - *flag* - When a function's body changes, its doc and the module blurb are reviewed and updated in the same change if behavior changed. *(reviewer-judged; no mechanical check)*
- **Tests for new logic, colocated by feature** - *flag* - New non-trivial logic ships with tests, placed with the feature they exercise. *(reviewer-judged; no mechanical check)*
- **Strong typing everywhere the language allows** - *block* - Code is fully typed under the language's strict checker (tsc --strict, mypy --strict, clippy, go vet/staticcheck, typed GDScript). Escape hatches (any, Any, interface{}) are flagged. *(reviewer-judged; no mechanical check)*

## Plan-time and review rules (the decision)

- **Open a brief before implementing** - *flag* - Before implementation edits, a brief exists in ai_workspace/briefs/ capturing the understanding, open ambiguities, options with tradeoffs, chosen approach, affected concepts, and dependencies. *(reviewer-judged; no mechanical check)*
- **Forward ambiguity to the user, never guess** - *flag* - Any ambiguity in implementation details, and in particular any uncertainty about a suggested abstraction (introduce one at all, which existing shape to reuse, how to merge look-alikes, how to resolve a registry near-match), is written to the brief's Ambiguities section and forwarded to the user as a question with options and tradeoffs. Implementation stays blocked until it is resolved.
- **Verify library versions against the network** - *flag* - Before adding or upgrading a dependency, confirm the current and appropriate version and the accurate, up-to-date API usage from the network, not from model memory. *(reviewer-judged; no mechanical check)*
- **Fetch external context the model lacks** - *flag* - When the user references something that needs external context the model does not fully know (a product, spec, event, or proper noun), check the network before proceeding. *(reviewer-judged; no mechanical check)*
- **Weigh extensibility and record the decision** - *flag* - Architectural choices (datastore, framework, tooling, module boundaries) are made with explicit consideration of extensibility and scale, and recorded as an ADR in ai_workspace/adr/ with the options and tradeoffs considered. *(reviewer-judged; no mechanical check)*
- **Consult the concept registry before inventing** - *flag* - Before introducing a new class, type, or paradigm, consult ai_workspace/registry/concepts.toml. An exact match means reuse; a clear gap warrants a new concept; a near-match is ambiguous and is forwarded to the user. New or changed concepts are recorded here once resolved. *(reviewer-judged; no mechanical check)*
- **Right abstraction (reviewer judgment)** - *judgment* - A new or reshaped abstraction fits the problem, reuses an existing shape where one fits, and does not over-engineer. Judged by the reviewer subagent, which escalates genuine uncertainty to the user rather than deciding.

## Advisory (knowledge capture)

- **Capture what you learned in the glossary** - *advisory* - After fetching external context to understand a domain concept the user did not know, offer to record it in docs/glossary/<topic>/ as a short entry: what it is, why it mattered here, and the non-obvious part.
- **Keep constants at the right scope** - *advisory* - Put constants that represent project-level choices in project configuration. Keep module-specific information and behavior constants with the module that owns them; do not expose implementation details as configuration unless users need to choose them.
- **Offload mechanical work to cheaper tools** - *advisory* - Route work no model can get wrong through `swe-harness offload` instead of doing it yourself: `offload exec -- <command>` to run and wait on tests or builds, `offload task draft` for commit, pull request, or report text from supplied inputs, `offload task digest` to summarize long logs, `offload task move` for file moves and renames, and `offload task replace` for exact replacements. Keep design, debugging, and real coding on the main model, run git commands directly, and do the task yourself when the command reports it was not offloaded.

<!-- generated for Codex and Antigravity -->
