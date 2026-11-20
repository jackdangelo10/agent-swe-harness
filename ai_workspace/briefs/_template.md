# Brief: <task>

Date: YYYY-MM-DD
Status: open | resolved

## Understanding

The goal restated in the agent's own words, including what success looks like.

## Ambiguities

Open questions that block implementation. Each is forwarded to the user with options and
tradeoffs. Implementation stays blocked while this section is non-empty. Clear each item
by recording the user's answer inline, then empty the section when all are resolved.

- [ ] <question> — options: A (tradeoff) / B (tradeoff). Recommendation: <one>.

## Options and tradeoffs

The approaches weighed for the task as a whole. If the choice is architectural, promote it
to an ADR and link it here.

## Chosen approach

What will be built, once ambiguities are resolved.

## Affected concepts

Concepts from `registry/concepts.toml` this task touches, creates, or changes. Flag any
near-match that needs the user's call.

## Dependencies

Libraries added or upgraded, each with the version verified against the network (not model
memory) and a note on current API usage.
