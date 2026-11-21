# Brief: harness-run verification (gap #5)

## Understanding
Today the verification verdicts are produced by the orchestrating model and pasted into
`swe-harness verify seal`. The seal binds them to the change-set fingerprint, but nothing proves
they came from real agents - the model could fabricate them. Gap #5: have the HARNESS spawn the
verification agents itself, so the verdicts are tool-produced, not relayed. Chosen approach (user):
the full fan-out, in Rust.

Ground truth confirmed: `claude` is on PATH; it supports `-p/--print`, `--output-format json`,
`--model <m>`, `--append-system-prompt`, and `--json-schema <schema>` for structured output. The
`[verify]` and `[verify.models]` config blocks exist in harness.config.toml but are NOT yet parsed
into Rust.

## Approach
1. **Config**: add `VerifyConfig` (and `verify: VerifyConfig` on HarnessConfig) parsing `[verify]`
   (max_agents, concurrency, small/large thresholds, skip_deterministically_confirmed) and
   `[verify.models]` (per-dimension model, default haiku).
2. **Dimension data**: a new `rules/verify_dimensions.toml` - the single source of truth for the
   per-dimension {id, rubric, deterministically_confirmed} that the skill currently holds as prose.
   The Rust command reads it; the skill is updated to point at it (no duplicated rubric text).
3. **Orchestrator** `src/commands/verify/run.rs` (`swe-harness verify run`):
   - change set = `changed_files`; diff = `git diff HEAD -- <changed>`. Empty -> seal clean.
   - size the change (small/medium/large) from the thresholds; run `check --changed` and, if clean
     and skip_deterministically_confirmed, auto-pass the confirmed dimensions.
   - for each judgment dimension, spawn `claude -p "<rubric + diff>" --output-format json
     --model <model>`, up to `concurrency` at once, in waves, capped at `max_agents`.
   - parse each child's JSON into a {id, verdict, evidence}; aggregate; seal via the existing path.
     Report pass/fail/blocked and exit accordingly.
4. **CLI**: `verify run` subcommand.

The integrity gain: the harness invokes Claude and parses the result, so the verdict text never
passes through the orchestrating model's hands.

## Ambiguities (resolved)
Resolved: the user chose REQUIRED/strict (ADR 0009), then walked it back to trusted-optional main
gate + strict merge gate after the lived cost (ADR 0010). Final state: main gate accepts any passing
record; the merge gate stays attested.

- [x] **Enforcement/cost fork.** Does the Stop gate REQUIRE a verify-run-produced seal (fully
  closes the trust gap, but forces API spend on every gate and a hard `claude`-on-PATH dependency),
  or does `verify run` remain an OPTIONAL trusted path beside manual sealing (integrity on demand,
  no forced cost, graceful when claude is absent)? This shapes whether the seal record must carry a
  "produced-by-harness" marker the gate checks. **Recommendation: optional trusted path for now** -
  mark harness-produced seals, let `verify status` show the provenance, but do not yet refuse a
  manual seal; revisit once it has mileage.

## Decisions (not forwarded)
- Rubric source of truth = new `rules/verify_dimensions.toml` (not embedded Rust strings, not left
  only in SKILL.md), so the two paths never drift. Matches the existing `rules/rules.toml` pattern.
- `verify run` degrades gracefully: `claude` absent or a child failing yields a clear error and no
  seal, never a false pass.
- Opt-in invocation: the Stop gate still only CHECKS the seal; `verify run` is how you PRODUCE it.

## Affected concepts
- New: `VerifyConfig` (config section), a `verify run` orchestrator, `rules/verify_dimensions.toml`.
  Extends the existing VerificationGate concept; `verify run` is a new sibling of `verify seal`.
- Registry: check `ai_workspace/registry/concepts.toml` for an orchestration/runner near-match
  before coding the orchestrator.

## Dependencies
`claude` CLI on PATH (new runtime dependency for `verify run` only). No new Rust crates expected
(std::process + existing serde/toml).
