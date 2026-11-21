# ADR 0009: Harness-spawned verification swarm (`verify run`)

Status: accepted

## Context

The verification gate seals per-principle verdicts bound to the change-set fingerprint, but the
verdicts were produced by the orchestrating model and pasted into `verify seal`. Nothing proved
they came from real agents - the model could fabricate a pass. We wanted the harness itself to
produce the verdicts.

## Decision

Add `swe-harness verify run`: the harness spawns one headless `claude -p` agent per verification
dimension over the current change set, parses each verdict from the JSON envelope, and seals an
**attested** record. A new `attested` bool on the record marks a harness-produced seal; the strict
gate honors only attested records, so a manual `verify seal` no longer satisfies the Stop gate.

Supporting pieces:
- `rules/verify_dimensions.toml` is the single source of the per-dimension rubrics, shared by
  `verify run` and the swe-verify skill, so the text never drifts.
- `[verify]` / `[verify.models]` config (parsed into `VerifyConfig`) sizes the fan-out: a small
  change is one combined agent, a large one is one agent per dimension, with per-dimension models.
- Each agent runs with its working directory set to an isolated empty temp dir, so it has no
  repository and no `.claude` hooks to reach - a verification agent cannot edit the repo, clear the
  ledger, or recursively trip the gate.

## Options considered

1. **Optional trusted path** - `verify run` marks attested seals but the gate still accepts manual
   ones. No forced cost, graceful without `claude`. Rejected: the user chose to actually close the
   trust gap, not just offer it.
2. **Full fan-out in Rust, strict gate** (chosen) - the gate requires an attested seal. Closes the
   trust gap; costs API tokens on every gate and hard-requires `claude` on PATH.
3. **Attestation log only** - keep pasted seals but record a tamper-evident log. Rejected: still
   relays model output, so it does not remove the trust.

## Consequences

- Every gate pass now spends API tokens (one agent per judged dimension, minus the deterministically
  confirmed ones) and depends on the `claude` CLI being installed and authenticated.
- The agents judge the full touched set (code plus any accompanying ADR/brief), with untracked new
  files included via a reversed intent-to-add, so new files are judged rather than invisible.
- **Residual trust limit (honest):** `attested` is a plain boolean in a file on disk. Anyone who can
  write `ai_workspace/verification/latest.toml` can set it, so this raises the bar (you must forge
  the record file directly rather than paste through `verify seal`) but is not cryptographically
  tamper-proof. A signed or HMAC'd record keyed to a secret the orchestrator cannot read would close
  that gap; deferred until the plain-bool version has mileage.
- A spawned agent that fails or returns unparseable output fails the whole run, so a strict gate
  never seals a partial or fabricated result.
