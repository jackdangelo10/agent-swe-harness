# Brief: self-healing hook merge

## Understanding
`claude_settings::merge` installs the harness hooks into an existing `.claude/settings.json`
idempotently, keyed on the command string (`has_command`). So once a harness hook exists, a
re-run never touches it - including when its `matcher` has drifted from the canonical value. The
#5 fix changed the PreToolUse matcher `Bash` -> `Bash|PowerShell` without changing the command,
so existing installs silently keep the stale `Bash`-only matcher through every `init` re-run.

Goal: make the merge self-healing - when a harness hook is already present but its matcher
differs from the canonical `HARNESS_HOOKS` value, reconcile it, so a plain `swe-harness init`
(or any merge) brings an old install current.

## Approach
In `merge_into`, when an entry already carries the harness command:
- Compare the entry's `matcher` to the canonical matcher for that hook.
- If they differ AND the entry is harness-owned (every inner hook command is a harness command,
  so we are not rewriting the matcher of a user's combined entry), set the matcher to canonical
  and count a `heal`.
- If the command is absent, push a new entry as today and count an `add`.

Report both counts. `merge` returns `(String, MergeStats { added, healed })`; `install_hook_settings`
and `fresh_settings` are updated, and the init message distinguishes added vs healed.

## Ambiguities
- A *mixed* entry (the harness command sharing one entry with a user's own command) whose matcher
  is wrong: healing it would change the matcher the user chose for their own hook. **Resolved by
  NOT touching mixed entries** - the conservative default never breaks a user's config; only
  harness-owned entries self-heal. Not forwarded: this is the safe choice, not a real fork.

No open ambiguities. Implementation unblocked.

## Affected concepts
- New: `MergeStats` - a trivial `{ added, healed }` return struct for `merge`. Not a new paradigm;
  no registry near-match (it is a plain stats tuple given a name for call-site clarity).

## Dependencies
None. Pure edit to `src/commands/claude_settings.rs` plus its two call sites and tests.
