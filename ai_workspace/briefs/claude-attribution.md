# Brief: Disable Claude attribution on init

Date: 2026-12-03
Status: resolved

## Understanding

When the harness is initialized in a Claude Code project, prevent its default
commit trailers and pull request description attribution from being added. Keep
the change reversible through harness uninstall and preserve user-defined
attribution values.

## Ambiguities

None. The existing efficiency installer is the right integration point. The
Claude Code settings reference documents empty `attribution.commit` and
`attribution.pr` strings as the supported way to hide those defaults. Also set
`attribution.sessionUrl` to false when absent to suppress Cloud/Remote session
links; keep any explicit project values intact.

## Options and tradeoffs

1. Add a separate installer: isolates attribution but duplicates settings
   parsing, ownership, and uninstall behavior.
2. Extend the existing efficiency installer: shares its idempotent settings
   ownership and teardown, with a narrow addition to the managed defaults.

## Chosen approach

Extend EfficiencyInstall to add only missing attribution subkeys. Record each
added subkey in the existing ownership state and remove it on uninstall only if
its value is unchanged. Preserve existing custom values, including the explicit
`attribution: false` setting. Do not change built-in git instructions.

## Affected concepts

Reuse EfficiencyInstall and EfficiencyPolicy from `registry/concepts.toml`; no
new concept is needed.

## Dependencies

No dependencies. Claude Code's settings reference was checked on 2026-12-03:
https://code.claude.com/docs/en/settings-reference
