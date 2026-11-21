# agent-swe-harness — Design

A harness that makes generic LLM coding agents (Claude Code, Antigravity, Codex)
follow software-engineering discipline that they reliably drop as a repository grows.

Status: design draft · Date: 2026-11-20 · Targets: TypeScript/JS, Python, Rust, Go, GDScript

---

## 1. The core problem, stated precisely

`CLAUDE.md` (and `AGENTS.md`, Antigravity rules, etc.) is **passive context**. It sits
in the model's window competing with the task, the open files, the last error, and
everything else for attention. As a repo grows, signal-to-noise degrades and compliance
decays. You cannot repair a passive-context failure by writing more passive context.

The fix is to move each rule from *passive* to *active*: something that **runs, blocks,
and injects at the moment of the relevant action**. The design axis that matters most is:

> **How mechanically checkable is this rule?**

Every rule we care about falls on a spectrum:

- **Deterministic** — a script decides pass/fail with near-zero false positives.
  (file length, emoji in comments, type-hint presence, files-per-directory, workspace
  placement, "module has a top-of-file blurb".)
- **Detectable-but-fuzzy** — a tool flags candidates, a judge decides.
  (duplication / law-of-3, drift between parallel implementations, "this new class
  duplicates an existing shape", stale library versions.)
- **Judgment-only** — no linter will ever decide it.
  (is this the *right* abstraction, is this design extensible, should the agent have
  interviewed the user before writing code.)

The harness's job is to **push as much as possible toward the deterministic end**, and
for the irreducible remainder, replace "hope the agent read the rules" with a **forced
checkpoint** a different process runs.

---

## 2. Enforcement posture: tiered

Every rule is assigned a **tier**, which decides what a violation does.

| Tier | Name | On violation | For |
|------|------|--------------|-----|
| A | **Block** | Reject the edit / commit. | Deterministic rules, near-zero false positives. |
| B | **Flag-with-justification** | Warn + log + record in scorecard; blocks only until a justification exists (an ADR id, or an inline `harness:allow <rule> reason=...` pragma). | Detectable-but-fuzzy rules. |
| C | **Judgment** | Handled by the plan-time gate and the reviewer subagent, never by a linter. | Unmechanizable rules. |
| D | **Advisory** | Compiled into the agent docs as guidance; never checked, never blocks. | Knowledge-capture nudges (the glossary, §4.7). |

Tier B is the key to avoiding over-enforcement (see §10): it gives teeth without
false-positive tyranny. A real violation costs the agent one sentence of justification;
a false positive costs the same and is now auditable in the scorecard.

---

## 3. Architecture

### 3.1 Three layers

1. **Prevention** — guidance injected *at the right moment*, not one monolith.
   Right-moment beats right-content. Sourced from one canonical rule set (§7), compiled
   to each agent's native format.
2. **Detection** — deterministic gates: the validator CLI (§6) plus hooks that **reject**
   on Tier-A violations and flag Tier-B.
3. **Correction** — the plan-time gate (§8) and the reviewer subagent (§9) judge the
   fuzzy and judgment-only rules and force a fix-or-justify loop.

### 3.2 Two enforcement surfaces

Rules fire at different times, so there are two gates:

- **Edit-time gate** — post-edit / pre-commit. Judges the *artifact*: length, typing,
  comments, emojis, duplication, folder shape, workspace placement. Fast, deterministic.
- **Plan-time gate** — before work starts (and before adding a dependency or committing
  to an architecture). Judges *decisions*: abstractions, extensibility, library choice,
  ambiguity/interviewing, "do I need external context". A post-hoc linter cannot catch
  "you should have asked first"; that must gate before code exists.

### 3.3 Portability: agent-agnostic core + thin adapters

The three target agents have unequal config surfaces (Claude Code: rich hooks + skills +
`settings.json`; Codex: `AGENTS.md`, thin hooks; Antigravity: its own rules/workflow
system). Enforcement built into any one agent's native hooks will not port.

- **Core** = a standalone validator CLI (`swe-harness`) that is the single source of
  truth for every deterministic rule, driven by one config file (§5).
- **Universal enforcement** = git `pre-commit`, which behaves identically under every
  agent — the one layer we can count on everywhere.
- **Tighter loop where available** = native adapters that wire the *same* CLI into each
  agent's edit-time hook (Claude Code `PostToolUse`, …) for instant feedback.
- **Generated rules docs** = one canonical rule set compiles to `CLAUDE.md`, `AGENTS.md`,
  and Antigravity rules, so guidance never drifts from the validator or between agents.

Adding a fourth agent later is one adapter, not a rewrite.

### 3.4 Live enforcement loop (Claude Code): the verification swarm

The deterministic CLI is necessary but not sufficient — a linter you have to remember to
run is advice, not a harness. The harness's point is to **force** Claude to spend agents
and tokens verifying its own work before it is allowed to finish. On Claude Code this is
realized with three hooks plus one skill (`adapters/claude-code/`), all driven by the same
`swe-harness` binary:

- **`PostToolUse` hook** (`swe-harness hook post-edit`) — the moment Claude edits a file, the
  edited file is checked; a blocking violation exits non-zero so Claude must fix it first.
- **`PreToolUse` hook** (`swe-harness hook pre-tool-use`) — the command guard: before a shell
  command runs, config `[[guard.rule]]` deny/ask rules (regex on the command, an env escape
  hatch, staged-path and commit-message conditions) can block it or ask the user, with a reason.
- **`Stop` hook** (`swe-harness hook stop`) — the core gate. It refuses to let Claude end its
  turn while the change set is **unverified** or **failed**, telling it to run the swarm; a
  sealed-passing record, a clean tree, or an ambiguity awaiting the user release it.
- **`swe-verify` skill** — the swarm. When the Stop gate blocks, Claude fans out **one
  dedicated verification agent per engineering principle** (reuse, abstraction, intent, structure,
  typing, comments, errors, naming, tests, deps, extensibility, registry, docs-sync). Each
  agent judges the change and returns a `pass` / `fail` / `blocked` verdict with evidence.
  `fail` sends Claude back to fix; `blocked` (abstraction ambiguity) is forwarded to the
  user with options and tradeoffs; all-`pass` seals the gate. **Each dimension runs on the
  cheapest model that can make its judgment** — mechanical checklist dimensions on Haiku,
  reasoning dimensions (reuse, extensibility, registry) on Sonnet, the hardest abstraction
  call on Opus (9 / 3 / 1). Spending frontier tokens to check for emojis is exactly the
  waste the harness exists to prevent.
- **`SessionStart` hook** (`swe-harness hook session-start`) — injects the live rules
  reminder, the current gate state, and any open brief ambiguities every session.

The change set is scoped to the files the agent actually edited: the `PostToolUse` hook
records each edited path into a ledger (`ai_workspace/verification/touched.txt`), and the
gate keys on an FNV-1a fingerprint of those files' current contents — not the whole
uncommitted tree. This matters: pre-existing dirty files and tool-written scaffolding (such
as `swe-harness init`'s own output, which is written by the CLI, not an `Edit`/`Write`) never
enter the gate. Any further edit changes the fingerprint and re-arms the gate; a passing seal
clears the ledger so the next edits start a fresh change set. The ledger and verdict records
live under `ai_workspace/verification/` (gitignored, per-working-tree).

**Honest limit:** this channels the honest path and makes skipping verification impossible;
it cannot stop an agent that fabricates verdicts. It makes doing the work the path of least
resistance, not a theorem.

---

## 4. Rule catalog

Legend: **A** = block, **B** = flag-with-justification, **C** = judgment.

### 4.1 Artifact rules (edit-time)

| Rule | Tier | Mechanism | Notes / trap |
|------|------|-----------|--------------|
| No emojis in code/comments | A | regex | — |
| Module blurb present (top-of-file) | A | parse first doc node | per §4.4 |
| Function/class doc present | A | AST: every exported symbol documented | per-language convention |
| Procedural body comments | B | comment-density heuristic → reviewer | quality is fuzzy |
| Strict typing / type hints | A (B for GDScript) | per-language type checker | §4.3 |
| File length | **B** | line counter | trigger to *consider* splitting, never auto-split |
| Files-per-directory | **B** | folder-shape validator | triggers nesting-by-feature |
| Filename matches primary symbol | A | AST + path | — |
| Transient files under `ai_workspace/` | A | path validator | §4.2 |
| Duplication / law-of-3 | B | jscpd / similarity → flag | never auto-dedup |
| No swallowed errors / bare except | A | lint rule | — |
| No dead / orphaned code | B | dead-code tool | leading cause of drift |
| No import cycles | A | import-graph tool | enforces feature boundaries |
| Feature imports public interface only | B | import-graph + boundary rules | — |
| No magic numbers / stray config | B | lint rule | central config is the SSOT |
| Docstring sync on body change | B | diff: body changed, doc did not | keeps §4.4 blurbs fresh |
| Tests present for new logic, colocated | B | coverage + path check | reinforces feature layout |

### 4.2 `ai_workspace/` — the agent's scratch and memory

All **transient** agent output lives here, never in the repo proper or `docs/`.
"Transient" = anything that is not durable project source, tests, config, or user-facing
docs. The path validator blocks writes like `plan.md`, `notes.md`, `TODO.md`,
`*-summary.md`, handoff records, and brainstorming anywhere outside `ai_workspace/`.

```
ai_workspace/
  README.md              how agents must use this directory          [committed]
  briefs/                one per task: plan-time interview + decisions [committed] (§8)
    2026-11-20-<slug>.md
  adr/                   architecture decision records                [committed] (§4.5)
    0001-<slug>.md
  registry/
    concepts.toml        the concept registry                        [committed] (§4.6)
  scratch/               transient brainstorming, safe to delete      [gitignored]
  history/               records meant for other agents / handoffs    [gitignored]
```

Durable records (`adr/`, `briefs/`, `registry/`, `README.md`) are committed so a fresh
clone keeps the decision history and concept map; only `scratch/` and `history/` are
gitignored. See ADR-0002.

### 4.3 Typing, per language

Strong typing is not just one rule — it is the infrastructure that makes **drift**
(the reimplementation / loss-of-parity problem) *mechanically detectable*: change a
shared shape under a strict checker and every stale call site lights up. Prioritize it.

| Language | Tool(s) | Enforced |
|----------|---------|----------|
| TypeScript/JS | `tsc --strict`, `typescript-eslint` | strict on; `any` is a Tier-B flag |
| Python | `mypy --strict` or `pyright` | full annotations; `Any` flagged |
| Rust | `rustc` + `clippy` | inherent; `clippy::pedantic` selected lints |
| Go | `staticcheck` / `golangci-lint`, `go vet` | inherent; vet clean |
| GDScript | `gdtoolkit` (`gdlint`, `gdformat`) | **typed GDScript**: require `: Type` hints (Tier B — opt-in in the language, so flagged not blocked) |

### 4.4 Comment format (your spec, made checkable)

Every file follows exactly this shape:

1. A concise module blurb at the top: what this module does. (Tier A: presence.)
2. For each function/class, a concise doc in the language's convention (TSDoc, Python
   docstring, Rust `///`, Go doc comment, GDScript `##`) stating parameters and returned
   values. (Tier A: presence. Tier B: quality.)
3. Inside bodies, one-line / same-line procedural comments — a step-by-step walkthrough
   of what the code does. (Tier B: density heuristic, reviewer judges quality.)

No emojis. No bloated prose. Functional, to the point.

### 4.5 ADR format (lightweight)

Every non-trivial architectural choice drops one file in `ai_workspace/adr/`. This single
artifact operationalizes "consider extensibility/scalability" and "present options with
tradeoffs", and gives future agents the *why* — the context a rules doc can never hold.

```
# ADR-0001: <title>
Date · Status: proposed | accepted | superseded-by ADR-00NN
## Context            what forced a decision
## Options considered each with tradeoffs (the interview record)
## Decision           what we chose
## Consequences       extensibility / scalability / migration implications
```

### 4.6 Concept registry

A living index of the repo's core abstractions and where each lives. The agent must
consult it before inventing a new class/paradigm — reimplementation happens because the
agent does not *know* the thing already exists. This attacks the root cause of drift and
bad-abstraction, not the symptom.

```toml
# ai_workspace/registry/concepts.toml
[[concept]]
name = "Item"
kind = "base-class"
location = "src/items/item.gd"
purpose = "Base for all inventory items."
implementers = ["Weapon", "Food", "Potion"]
invariants = ["use() is idempotent when count == 0"]
```

The reviewer subagent checks every new class/type against this registry. An **exact**
match means reuse the existing concept; a **clear** gap means a new concept is warranted;
a **near-match** (something close but not identical) is ambiguous and is escalated to the
user per §9 rather than guessed. New or changed concepts are only written here after the
decision is resolved and recorded.

### 4.7 Glossary (knowledge memory)

The human-facing counterpart to the concept registry. The registry is *code memory* (what
abstractions exist, for agents); the glossary is *knowledge memory* (what was learned
about the domain, for people). Both encode the same instinct — do not re-derive what is
already known — one pointed at the codebase, one at the world.

Lives at `docs/glossary/<topic>/`, committed, one short Markdown entry per concept
(`python/`, `machine-learning/`, `linear-algebra/`, …). Tied to the `external_context`
rule: after the agent fetches external context to understand a domain concept the user did
not know, it offers an entry capturing what it is, why it mattered here, and the
non-obvious part.

This is **tier D (advisory)** on purpose. There is nothing to mechanically check and
blocking a commit over a missing glossary entry would be absurd; it is a nudge. See
ADR-0003 for why the advisory tier was added rather than forcing this into flag or
judgment. A team shares what it learns by default; gitignore `docs/glossary/` to keep it
private.

### 4.8 Baseline (the ratchet)

A repo adopting the harness rarely satisfies every block-tier rule (strict typing above
all). Blocking every edit until the whole codebase conforms is a non-starter, so the harness
carries a **baseline** at `.harness/baseline` (configurable, committed; it and the config file resolve at the git worktree root, so a linked worktree or a run from a subdirectory uses its own): a per-rule, per-file
count of grandfathered hits, grouped by rule (`[typing]` then `src/legacy/entity.gd 4`).
`swe-harness check` then, per rule and file: **not listed** → the full rule applies (so new
files are clean from day one); **count == listed** → grandfathered; **count > listed** → a
regression that fails; **count < listed** → the baseline is stale and fails at the rule's
tier until `baseline update` lowers it. That last case is the ratchet: fixing hits forces
the count down, and it can never climb back. Adoption is one command — `baseline update`
freezes today's hits — after which strict rules are live for all new and edited code while
the legacy debt is tracked and shrinking.

---

## 5. Configuration

The config is **TOML** (see ADR-0001); `swe-harness init` scaffolds it. It selects active
languages and overrides rule tiers and thresholds per project — it never restates rule
text, which lives only in `rules/rules.toml`. Keys match rule ids. Excerpt:

```toml
# harness.config.toml
languages = ["typescript", "python", "rust", "go", "gdscript"]

[workspace]
dir = "ai_workspace"
allow_transient_outside = false

[rules.file_length]
tier = "flag"       # flag, never block — see §10
max_lines = 500

[rules.typing.python]
tier = "block"
tool = "mypy"
strict = true
```

The live file at the repo root is the authority; the above is illustrative. Tier choices
are deliberate: `file_length` and `dir_file_count` are **flag**, never block — see §10.

Config also adapts the harness to a repo's own shape: **`[files]` `include`/`exclude`** globs
say which walked files count as code; **`[workspace]`** overrides the `briefs`/`registry` paths
(or `registry_command` generates the registry), disables either with `""`; **`[docs]` `append`** compiles Markdown verbatim into the
generated docs so they carry project facts and replace a hand-written file; **`[[guard.rule]]`**
is the PreToolUse command guard (§3.4); and the **`[[check.*]]`** project checks let a repo
express its own checker in config, each with its own tier: `ban` (a banned regex, scoped by
globs, exemptions, and line part: comment/code/string), `path_rule` (allowed only in folders),
`structure` (required files and headings per folder), and `script` (an escape-hatch whose
`path:line` output becomes findings). `[secrets]` requires sensitive patterns be gitignored and never tracked; `[tests]` keeps test files in their per-language locations. `check --parity <cmd>` confirms the harness matches the
script it replaces before you retire it.

---

## 6. The validator CLI (`swe-harness`)

Agent-agnostic, language-aware, one binary. Commands:

- `swe-harness init` — scaffold `harness.config.toml`, the canonical rules, `ai_workspace/`,
  the reviewer, the generated rules docs, and the live Claude Code layer (`.claude/`: the
  hooks, the `swe-verify` skill, and the reviewer subagent), plus the transient `.gitignore`
  entries. (It prints a hint to install the git `pre-commit` hook, which it does not write.)
- `swe-harness check [paths…]` — run all applicable rules; exit non-zero on any Tier-A
  violation or unjustified Tier-B. JSON output for adapters, human output for terminals.
- `swe-harness plan <task>` — open/append a brief in `ai_workspace/briefs/` and set the
  plan lock (§8).
- `swe-harness deps <pkg>` — check a library's current/appropriate version against the
  network before it is added (satisfies the "don't trust model memory for versions" rule).
- `swe-harness score` — print the scorecard (§11).
- `swe-harness rules compile` — regenerate `CLAUDE.md` / `AGENTS.md` / Antigravity rules
  from the canonical set.
- `swe-harness hook <post-edit|stop|session-start>` — the Claude Code hook handlers that make
  enforcement live (§3.4); each reads the hook's JSON payload on stdin and speaks the protocol back.
- `swe-harness verify <fingerprint|changed|status|seal>` — the verification gate (§3.4):
  fingerprint the change set, list changed files, read the gate status, or seal the swarm's
  per-principle verdicts (JSON on stdin) into a record.
- `swe-harness graph [paths…]` — emit the semantic graph (constructs per file with their doc comments, import edges — Rust `mod`, Python `import`, GDScript `preload`/`extends` — and symbol-to-symbol reference edges, all parsed with tree-sitter) as versioned JSON; `--packages` rolls up to directories, `--symbols` keys every definition by name: the deterministic core of the visibility index (ADR-0006/0007/0008).
- `swe-harness explain <walkthrough.json>` — validate an AI-authored walkthrough against the graph: every citation must resolve to a real construct, in place; a moved or missing one fails. The harness keeps the AI overlay honest (ground truth vs inference, ADR-0006) without writing the prose.

Internally, `check` implements every deterministic rule in Rust (duplication via normalized
logical-line windows, import cycles via Tarjan SCC, the file/folder/comment/error checks),
dependency-free; only `graph` pulls a runtime dependency (tree-sitter), and `lint` (ADR-0004) shells to the per-language tools in §4.3.

---

## 7. Canonical rule set and generated docs

One source (`rules/*.md` or a structured `rules.yaml`) holds each rule's statement,
rationale, tier, and examples. `swe-harness rules compile` emits:

- `CLAUDE.md` — Claude Code.
- `AGENTS.md` — Codex.
- Antigravity rules file.

The docs are **generated, never hand-edited**, so the three agents and the validator can
never disagree about the rules.

---

## 8. Plan-time gate (the novel, judgment-handling part)

Triggered at the start of a task, and before adding a dependency or committing to an
architecture. It produces/updates a **brief** in `ai_workspace/briefs/`:

```
# Brief: <task>
## Understanding        restated goal
## Ambiguities          open questions — MUST be empty before coding
## Options + tradeoffs   (feeds an ADR if architectural)
## Chosen approach
## Affected concepts     checked against the concept registry (§4.6)
## Extensibility notes
## Dependencies          each verified via `swe-harness deps`
```

**Enforcement bridge:** `swe-harness plan` writes a plan lock recording the brief's state.
The edit-time gate reads it: if a brief exists with a non-empty *Ambiguities* section,
implementation edits are flagged (Tier B) — "unresolved ambiguities; interview the user or
record the resolution first." This carries plan-time intent into the deterministic layer,
so it works even on agents without native plan hooks. The strong version of the
"interview until certain" rule is thus mechanized: no clean commit while questions are
open.

---

## 9. Reviewer subagent (Tier C)

For rules no linter can decide (right abstraction, genuine extensibility, comment
*quality*, concept-registry conformance of a new class). Runs as a subagent on the diff,
reads the registry and relevant files, and returns structured findings that feed the
scorecard and, where it recommends change, a fix-or-justify loop. It judges; it does not
auto-refactor.

**Abstraction ambiguity escalates to the user — it is never resolved autonomously.**
When the reviewer (or the agent during planning) is uncertain about a *suggested
abstraction* — whether to introduce a new one at all, which existing shape to reuse, how
to fold several similar things into one, or how to resolve a near-match against the
concept registry (§4.6) — it does not pick. It forwards the decision to the user as a
question, through the **same channel as the plan-time interview**: the open question is
written to the brief's *Ambiguities* section (§8), and the plan lock keeps implementation
edits flagged until the user answers. Options and tradeoffs are presented; the resolution
(and the chosen rationale) is then recorded as an ADR (§4.5) and, if it creates or changes
an abstraction, in the registry. This makes "interview the user on abstraction ambiguity"
a mechanized gate, not a matter of the agent remembering to ask.

---

## 10. Tensions and anti-goals (read before tuning any threshold)

Over-enforcement produces the *opposite* pathology. The harness must hold both sides.

- **Reuse vs. over-abstraction.** Law-of-3 and YAGNI pull opposite ways; the law of 3 is
  itself the referee. So duplication is **flag-only, never auto-refactor** — aggressive
  dedup manufactures bad abstractions.
- **File length vs. cohesion.** A hard "split at 500" creates the artificial fragmentation
  the organization rules exist to prevent. So length is a **flag** — a prompt to consider
  splitting, with judgment about whether the code is genuinely cohesive.
- **Directory count vs. premature nesting.** Same logic: flag, then judge whether a
  feature boundary actually exists before carving `items/food/`.
- **Guidance quality is unmechanizable.** Do not try to lint good abstraction into
  existence; route it to §9.

Anti-goal: a harness that is just "CLAUDE.md that runs" with no teeth, or one so rigid it
degrades code quality to satisfy counters. The tiered model exists to steer between these.

---

## 11. Scorecard

You cannot tell whether the harness helps without measuring. `swe-harness score` tracks,
over repo growth: duplication %, avg/max file length, type coverage, import-cycle count,
dead-code count, files-per-directory distribution, Tier-B justification rate (and which
rules get justified most — a signal of a mis-tuned threshold), and ADRs per architectural
change. This is how we prove the harness earns its friction.

---

## 12. Roadmap and status

- **Phase 0 — Foundations. [done]** `harness.config.toml` (TOML, not YAML; ADR-0001),
  `ai_workspace/` conventions (README, ADR, registry, brief templates), canonical rule set
  (`rules/rules.toml`) + `rules compile`.
- **Phase 1 — Deterministic core. [done]** The `swe-harness` CLI (Rust): `check` with the
  deterministic checks, `rules compile` to `CLAUDE.md`/`AGENTS.md`, git pre-commit, Claude
  Code `PostToolUse` snippet. The harness passes its own rules.
- **Phase 2 — Flaggers. [done]** `harness:allow` justification pragma; scorecard (`score`);
  checks for swallowed errors and import cycles; external linter layer (`lint`) backing the
  typing rule (ADR-0004 separates `check` from `lint`).
- **Phase 3 — Plan-time. [done]** `plan` (brief authoring + status), the briefs ambiguity
  gate (the plan lock is realized by scanning briefs, not a separate file), `registry`
  (list/check), `deps` (crates.io/npm/PyPI version lookup).
- **Phase 4 — Judgment + portability. [done]** Agent-agnostic reviewer (`reviewer/REVIEW.md`)
  plus a Claude Code `harness-reviewer` subagent; Codex and Antigravity adapters (both read
  the generated `AGENTS.md`).
- **Phase 5 — Live enforcement. [done]** The hooks that wrap Claude Code (§3.4): `hook`
  (post-edit / stop / session-start) and `verify` (fingerprint / changed / status / seal)
  commands, plus the `swe-verify` skill that fans out one verification agent per principle.
  The Stop gate forces verification before a turn can end.
- **Duplication. [done]** `duplication` (law-of-3) now has a dedicated checker: normalized
  logical-line windows, flagged on the third recurrence above the token threshold.

### Not yet implemented (next)

Declared in `rules/rules.toml` but without a dedicated checker yet, so currently enforced
only by the verification swarm or the reviewer: `dead_code`, `docstring_sync`,
`filename_symbol`, `magic_values`, `body_comments` density, `tests_for_logic`,
`feature_boundaries`. Also pending: per-directory config overrides for monorepos, and an
`init` language flag (today it writes the full language list for the user to trim). These are
the natural next increment. (`swe-harness init` now installs the live Claude Code layer —
hooks, the `swe-verify` skill, and the reviewer — alongside the config and docs, **merging**
its hooks into an existing `.claude/settings.json` rather than overwriting it. `swe-harness
uninstall` reverses an install exactly, keeping the user's own hooks, settings, and any
hand-written agent docs.)

---

## 13. Open questions

- ~~Config format: YAML vs TOML.~~ Resolved: TOML for all config and data (ADR-0001).
- Registry maintenance: agent-updated vs. derived from code vs. both.
- Monorepo/polyglot: per-directory config overrides for mixed-language repos.
- How strict should the GDScript typing flag escalate as a Godot project matures.
- Whether the plan lock should ever be Tier A (hard block on coding with open questions).
