# ADR-0012: Offload router for external executors

Date: 2026-12-09
Status: accepted

## Context

The user runs out of Claude usage on work no model can get wrong: drafting commit text,
waiting on tests, moving files, exact replacements, formatting reports, reading long logs.
They hold separate quotas on codex, Antigravity (`agy`), and can run ollama locally, and
want that work spent there first, cheapest tool first, with Claude kept for design,
debugging, and real coding. ADR 0011 routes between Claude models inside Claude Code; it
cannot reach another vendor's tool, because the Agent tool spawns Claude only.

Measured on this machine (2026-12-09): `codex exec` runs text tasks (`--sandbox read-only`)
and in-repo edits (`--sandbox workspace-write`) headlessly and prints its final message on
stdout. `agy -p` runs text tasks but does not read stdin, and in headless mode it denies
shell commands, exits 0, and prints nothing. `ollama run` is text generation only and has
no model pulled. `agy usage` reports remaining quota; codex exposes none.

## Options considered

- Extend EfficiencyPolicy (the Claude Code plugin). Rejected: it intercepts Claude requests
  and cannot start another vendor's process; a different mechanism with different failure
  modes would sit behind one name.
- A harness-owned controller that classifies every task. Rejected in ADR 0011 for the same
  reason as here: a classifier costs usage and its mistakes are silent.
- An explicit router command the orchestrating model calls. Chosen.

## Decision

Add `swe-harness offload`, configured by `[offload]` (OffloadConfig). The orchestrating
model decides a task is mechanical and names its kind and level; the router only executes.

- `offload exec -- <command>` runs a command with no model at all, waits, writes the full
  log under the workspace scratch directory, and prints the exit status and a bounded tail.
  It refuses `git`, which must run directly so the commit and merge guards see it.
- `offload task <kind>` walks the executors cheapest first (ollama, antigravity, codex by
  default) and uses the first that is available and succeeds. Text kinds (`draft`,
  `digest`) run in an empty Sandbox, so the executor cannot reach the repository. Edit
  kinds (`move`, `replace`) run in the repository with the executor's own write sandbox.
- Availability is the program on PATH, a model for the requested level when the command needs
  one, and an optional probe command (for codex and Antigravity it fails when signed out, and
  the message names the sign-in command). There is no quota accounting; a failed
  executor is skipped and the next one is tried.
- Success is never inferred from the exit status alone: output must be non-empty, must not
  begin with `CANNOT:`, and for edit kinds must end with a `DONE` line.
- An edit executor must not move git refs. The router snapshots HEAD and every ref and
  fails loudly if they differ afterwards. If an executor fails after changing the working
  tree, the router stops instead of handing a half-changed tree to the next executor.
- Nothing bypasses verification: files an executor changes are picked up by the existing
  PostToolUse shell ledger and face the same Stop and merge gates as any other edit.
- Every child carries `SWE_HARNESS_OFFLOADED`, and `offload task` refuses to run under it,
  so an executor that reads the generated rules cannot route its task onward.
- When nothing succeeds the command exits non-zero and says so; the orchestrator does the
  task itself. Git staging, commits, and pushes stay as direct commands: they need no model
  and must pass the guards.

Antigravity's headless mode denies any command it has no allow-rule for and then ends the turn
with no output. Its default `edit` command therefore passes session-only settings (`--settings`,
never saved): workspace access only, plus `command(...)` allow-rules for moving, listing,
searching, and reading files. Writing git commands are not allowed. A task that needs a command
outside the list fails cleanly and falls through to codex. `--dangerously-skip-permissions`
is not used.

Model names are not pinned where the tool can list them. An executor may name a `models`
command; a level whose model contains `*` is then matched against the listed ids at run time
(Antigravity: `agy models`, levels `*-low`, `*-medium`, `*-high`). A failed listing or no match
makes the executor unavailable with that reason. Codex uses its own default model.

## Consequences

One new subsystem and config block; no new dependency. The router is useful only where the
external tools are installed and signed in, and degrades to "do it on Claude" otherwise.
Classification remains the orchestrator's judgment and is not enforced. The Antigravity level
patterns assume its ids keep a level suffix; if that changes they are project configuration. Input rewriting ("modelese") is not
built: the user chose caching and concision only.
