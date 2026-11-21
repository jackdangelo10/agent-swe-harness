# ADR 0010: Trusted-optional main gate, strict merges

Status: accepted (supersedes the strict-everywhere decision in ADR 0009)

## Context

ADR 0009 made the Stop gate strict: only an attested `verify run` record satisfied it, so every
code change spent one `claude -p` agent per dimension. In practice that proved disproportionate for
a solo, single-trusted-agent workflow:

- The attested gate closes a verdict-FABRICATION gap, which matters in an untrusted or multi-party
  setting. In a solo loop where the developer trusts their own agent and reviews their own merges,
  that threat is largely absent, so the guarantee buys little.
- The cost was high and sometimes pathological. One feature (the lane merge gate) took fourteen
  `verify run` cycles to land: the early ones caught real bugs, but the long tail was marginal -
  test coverage of thin I/O wrappers, DRY of test fixtures, a one-line stale doc, and a `typing`
  dimension that flip-flopped on the same code until a schema was added. Each cycle cost API spend
  and minutes.

## Decision

- **Main Stop gate: trusted-optional.** `gate_from_record` accepts a passing record whether it was
  sealed by the swe-verify skill's in-session agents or by `verify run`. The attestation flag is
  recorded but no longer required by the main gate, so routine edits pay the in-session agent cost,
  not a per-edit `claude -p` run.
- **`verify run` stays** as the attested, tool-produced path for when that guarantee is wanted.
- **Merge gate stays strict.** `lane_gate` keeps the attestation requirement, so a subagent lane
  still needs an attested `verify lane` record before `git merge <branch>`. The merge is the real
  integrity chokepoint (unseen lane changes entering main) and is far rarer than an edit, so the
  cost is proportionate there.
- **Retune the two noisy rubrics** in `rules/verify_dimensions.toml`: `typing` fails only for an
  actual escape hatch (not style), and `tests` does not demand unit tests of thin I/O wrappers or
  agent-spawning code (integration/e2e and testing the pure logic they call suffice).

## Consequences

- Cheap, fast routine iteration; the integrity guarantee is kept exactly where it is worth paying
  for (merges).
- `attested` remains on the record and meaningful; the strict posture is one line away (restore the
  `!attested -> Missing` check in `gate_from_record`) if a future setting wants it back.
- This is the "optional trusted path" originally weighed in ADR 0009's options; the strict trial
  provided the evidence to choose it.
