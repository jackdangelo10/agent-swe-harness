# ADR-0003: Glossary as knowledge memory, and the advisory tier

Date: 2026-11-20
Status: accepted

## Context

The user keeps a learning record while building with AI — a glossary split by topic
(`glossary/python/`, `glossary/machine-learning/`, …) capturing domain concepts they did
not previously know. The question was whether this belongs in the harness, given it is not
an enforcement of coding behavior in the same way the other rules are: there is nothing to
mechanically check, and blocking a commit over a missing glossary entry makes no sense.

The harness so far governs how the agent writes code. The glossary governs capturing
understanding of the domain. Different axes — but the glossary is a clean counterpart to
the concept registry: the registry is code memory (what abstractions exist, for agents),
the glossary is knowledge memory (what was learned about the world, for people). Both
encode "do not re-derive what is already known."

## Options considered

- **Out of scope** — leave the glossary as a personal practice, not part of the harness.
  Keeps the rule set purely about code, but drops a genuinely useful, repeatable behavior
  the harness could make consistent across projects.
- **Force it into flag or judgment** — model it as an enforced rule. Wrong fit: flag
  implies a justification-blocking gate, judgment implies the reviewer should nag about
  missing entries. Both add noise and misrepresent a soft nudge as enforcement.
- **Add an advisory tier (chosen)** — introduce `advisory` as the weakest rung of the
  tier spectrum (block → flag → judgment → advisory): compiled into the agent docs as
  guidance, never checked, never blocks. Home the glossary there, tied to the
  `external_context` rule, stored at `docs/glossary/<topic>/`.

## Decision

Add the `advisory` tier and the `glossary_capture` rule. The glossary lives in
`docs/glossary/`, committed by default, human-facing.

## Consequences

The tier spectrum now spans the full range from deterministic gate to pure nudge, giving a
principled home to future soft guidance, not just the glossary. The glossary is recorded as
a concept (knowledge memory) and documented in `docs/glossary/README.md`. The risk is
diluting the "rules are enforced" message by listing an unenforced item in the rule set;
mitigated by labeling the tier explicitly and grouping advisories in their own section of
the compiled docs. A team shares learning by default; the directory can be gitignored to
keep it private.
