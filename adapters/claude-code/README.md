# Claude Code adapter

Runs `swe-harness check` after each file edit, so violations surface immediately rather
than at commit time.

## Install

Merge `settings.snippet.json` into `.claude/settings.json` (create the file if it does not
exist). The snippet registers a `PostToolUse` hook that fires after `Edit`, `Write`, and
`MultiEdit`.

The `swe-harness` binary must be on `PATH`, or replace `swe-harness` in the command with an
explicit path such as `./target/release/swe-harness`.

## Scope and a known limitation

The snippet checks the whole working directory on every edit. That is simple and always
correct, but on a very large repo it is broader than needed. A per-file version would pass
only the edited path to `check`; that requires reading the edited file path from the hook's
JSON payload on stdin, which is left for a follow-up once the payload shape is pinned down.
Until then, the whole-directory check is the safe default.

Findings print to the hook output. Because this is edit-time feedback, it is advisory here:
the committing gate that actually blocks is the git `pre-commit` hook in `../git/`.
