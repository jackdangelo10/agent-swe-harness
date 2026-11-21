# Brief: change-set scoping (gaps #1, #3, #4)

## Understanding
The verification gate's change set is defined solely by the edit-tool ledger (`record_touched`,
called only from the PostToolUse Edit/Write hook). Three consequences, all reported from a real
install:

- **#1 shell edits are invisible.** A file written via the Bash tool (sed, redirect, a script)
  never calls `record_touched`, so it is never fingerprinted or gated. A shell-edited file can be
  committed without the gate ever seeing it.
- **#3 the deterministic shortcut never applies.** The swe-verify skill runs `swe-harness check .`
  over the whole repo; one pre-existing violation anywhere means it never passes clean, so the
  "skip what the checker already proved" optimisation never fires.
- **#4 notes trigger the full swarm.** `record_touched` records any path, so editing a brief or a
  memory note makes the fingerprint dirty and the Stop gate demands the code swarm - which then
  nitpicks prose. The swarm verifies code principles; a notes-only change needs no swarm.

## Approach
- **#4 source-scope the gate.** `changed_files` (the gate's view, used by the fingerprint and the
  skill) filters to source files - those `Language::from_path` recognises (rs/py/gd/ts/js/tsx/
  jsx/mjs/cjs/pyi/go). A change touching only non-source -> empty change set -> `CLEAN` -> no
  swarm. Deterministic checks still run at post-edit time and via `check`.
- **#3 scope the check to the change.** Add `swe-harness check --changed`: it scans only
  `changed_files(workspace)` instead of the repo. The swe-verify skill's step 2 uses it, so a
  clean *changed set* enables the skip even in a repo with legacy violations elsewhere. `check .`
  stays for full audits.
- **#1 catch shell edits via git, without re-including pre-existing dirt.** The ledger avoids git
  on purpose so the repo's pre-existing dirty files never trip the gate. To tell a *session* shell
  edit from pre-existing dirt:
  - `SessionStart` snapshots the already-dirty paths (`git status --porcelain`) into
    `verification/baseline_dirty.txt` (write-if-absent, so resume keeps the original baseline).
  - A new `PostToolUse Bash` hook (`hook post-bash`) runs after every shell command and records
    each source file that is dirty now and was NOT dirty at baseline - a genuine session edit -
    into the same ledger. So a shell edit is tracked the moment it happens, before any later
    commit clears the tree, and the Stop gate sees it like any edit-tool change.
  - The new hook is wired into `HARNESS_HOOKS`; existing installs pick it up on the next `init`
    (merge adds absent hooks).

## Ambiguities
- **One edge remains for #1, documented not fixed:** a single Bash call that BOTH edits and commits
  a file (`sed ...; git commit -am`) leaves the tree clean, so `post-bash` sees nothing dirty and
  the edit is missed. Fully closing this needs a *session watermark* (diff baseline-HEAD..HEAD for
  committed-this-session changes), which in turn must advance on each seal so verified commits are
  not re-flagged - a larger lifecycle change. **Decision: ship the working-tree approach now (it
  catches the common shell-edit-then-commit-separately case, including the reported one) and offer
  the watermark as a follow-up.** This is surfaced to the user, not silently chosen.
- **Non-git repos / git failure:** every git call degrades to "no extra tracking" (same behaviour
  as today), never an error.

## Affected concepts
- No new type/paradigm. New functions on the existing ledger (`record_session_baseline`,
  `git_status_paths`, `record_shell_changes`) and a `PostBash` hook event. `changed_files` gains a
  source filter. No registry near-match (these are ledger internals, not a reusable concept).

## Dependencies
`git` on PATH for #1 (optional - absent git just disables shell-edit tracking). No new crates.
