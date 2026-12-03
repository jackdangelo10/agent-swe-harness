# Brief: Constant scope guidance

Date: 2026-12-03
Status: resolved

## Understanding

Add a general tip to help contributors place constants at the right scope:
project-level choices belong in project configuration, while module-specific
information and behavior stay with the module that owns them.

## Ambiguities

None. This is requested as non-blocking guidance. It should complement the
existing magic-value rule without turning every constant into configuration.

## Options and tradeoffs

1. Expand the magic-value rule: keeps related guidance together, but makes a
   rule about naming and canonical definitions carry a separate scope concern.
2. Add a separate advisory rule: gives the distinction a clear, non-enforcing
   place in generated instructions.

## Chosen approach

Add an advisory rule to `rules/rules.toml`, then regenerate the agent-facing
documents through `swe-harness rules compile`.

## Affected concepts

Reuse Rule and CanonicalRuleSet from `registry/concepts.toml`. No new concept is
needed.

## Dependencies

None.
