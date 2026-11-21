# Brief: walkthrough generation (skill) + map overlay

Status: implementing. Follows the walkthrough validator (ADR 0006 AI overlay; `swe-harness explain`).
Date: 2026-11-20

## Understanding

The validator keeps walkthroughs honest but something must produce them. Per ADR 0006 the harness
does not write prose - an agent does. This adds a `walkthrough` skill that drives the agent to
generate a walkthrough from the semantic graph + source and self-validate it, plus a map overlay
that renders a walkthrough as a guided tour over the diagram.

## Scope

- A `walkthrough` skill (committed at adapters/claude-code/skills/walkthrough/SKILL.md, deployed to
  .claude/skills/): query `swe-harness graph`, read the source for the topic, emit a walkthrough
  JSON (title + steps, each citing real file/symbol/line), then run `swe-harness explain` and fix
  any failing citation before saving. Walkthroughs are saved under docs/walkthroughs/ (committed,
  human-facing, re-validatable in CI).
- Move the existing sample from ai_workspace/walkthroughs/ to docs/walkthroughs/ as the canonical
  home.
- Map overlay (next sub-increment, artifact): a Tour mode in the Atlas that steps through a
  walkthrough, highlighting each step's cited constructs and showing its prose.

## Design decisions

- Generation is agent-side (a skill), validation is harness-side (`explain`): the ADR 0006 seam.
  The skill's loop (generate -> explain -> fix) makes a citation to a nonexistent or moved
  construct impossible to ship. A real-but-irrelevant citation can still pass validation, so the
  skill requires reading the source (step 2) - accuracy of the prose stays the agent's job.
- docs/walkthroughs/ (not ai_workspace/) because a walkthrough is a durable, human-facing record,
  like the glossary; CI can re-run `explain` over it so explanations never silently rot.

## Ambiguities

None blocking. Deferred: a CI wiring example (documented, not added); the overlay's visual depth
(first cut is a step navigator that highlights cited constructs, not an animated path).

## Dependencies

None new. The skill shells to the existing `swe-harness graph` and `swe-harness explain`.
