# Brief: worktree/lane gating (gap #2)

## Understanding
A subagent working in its own git worktree ("lane") makes edits the main session's Stop gate never
sees - the ledger and gate are anchored to the main worktree. Today only a manual pre-merge review
protects those changes. We want the harness to gate a lane's changes instead of relying on review.

Two facts from the code shape the options:
- The harness already resolves config/baseline/ledger to the **git worktree root** (`base_dir`), so
  a worktree has its own independent verification state.
- The PreToolUse guard can **deny or ask** on a shell command (regex + staged files + commit msg),
  so it can intercept `git merge`.

## Options
1. **Merge-gate (recommended).** The merge is the real chokepoint and is fully in the harness's
   control, however the lane was created. Add `swe-harness verify lane <ref>`: it diffs the lane
   (its merge-base..ref), runs the swarm on that diff, and seals a lane record keyed to the ref. A
   guard rule then denies `git merge <ref>` until a passing lane record for that ref exists. Gates
   every lane at the point it enters the main branch; workflow-agnostic.
2. **Self-gating lanes.** Make each worktree run its own Stop gate (`verify run`) before handback.
   The per-worktree ledger already supports this, but whether a lane actually fires the hooks
   depends on how lanes are spawned (a separate `claude` session in the worktree fires them; an
   in-process subagent may not), which is Claude Code behavior the harness cannot force.
3. **Guard nudge (lightest).** A guard rule that ASKS for confirmation on `git merge` of a lane
   ("is this lane verified?"). No real enforcement - just a prompt. Config-only, no new code.

## Ambiguities (resolved)
- [x] **Workflow and approach.** User confirmed: in-process subagents, each in its own worktree at
  `.claude/worktrees/agent-<id>/` on branch `worktree-agent-<id>`, branched from an old base and
  rebased onto main. Lanes never self-merge. The user merges in the main checkout with
  `git merge --ff-only <branch>` after a review subagent and a test re-run. Chosen: **the merge-gate
  (Option 1)** - the user named it ("a hook at the merge, or `swe-harness verify run` on the merged
  diff"). The chokepoint is the local `git merge --ff-only <branch>`.

## Decided design
- `swe-harness verify lane <ref>`: diff the incoming change (`git diff HEAD...<ref>`), run the
  attested swarm on it (reusing `verify run`'s orchestration), and seal a **lane record** keyed to
  the lane's tip SHA at `{workspace}/verification/lanes/<sha>.toml`.
- A built-in PreToolUse merge-gate (not a config rule): deny `git merge ... <branch>` unless a
  passing attested lane record exists for that branch's current tip SHA. Rebasing or amending the
  lane changes its SHA, so a stale verification no longer counts - it must be re-verified.
- The lane swarm judges every dimension (no deterministic-skip), since the lane's files are not in
  the main ledger; thoroughness over cost at the merge chokepoint.

## Noted, not built (workflow/config, not harness code)
- Stale base: lanes must rebase first - a lane-brief concern.
- Varying commit trailers: addressable with a guard `commit_msg_requires` rule in the project
  config, but the required trailer is project/model-specific, so it is left to config.

## Dependencies
Builds on `verify run` (#5). The merge gate is a built-in PreToolUse check (in `hook.rs`, before
and independent of any config guard rules) that looks up the lane record itself.
