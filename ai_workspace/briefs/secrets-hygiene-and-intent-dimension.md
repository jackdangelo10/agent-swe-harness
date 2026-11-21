# Brief: secret/gitignore hygiene + the `intent` verify dimension

Status: proceeding - design choices recorded below with rationale; no blocking ambiguity.
Date: 2026-11-20

## Understanding

First increment of the visibility direction (ADR 0006). Two features on the existing
architecture:

1. Secret/gitignore hygiene: a repo-level check that sensitive patterns (.env, keys, creds)
   are covered by .gitignore, and that no git-tracked file matches one (a committed secret).
2. The `intent` verification dimension: a new swarm agent that flags code which compiles and
   passes but is probably not what was intended.

## Design decisions (chosen, with rationale)

- Secrets check lives in a new module `src/check/secrets.rs`, wired into `evaluate_raw` next to
  `structure_check` (whole-repo, part of `check`/`score`/gate, not the per-file edit path).
  Reuses the existing whole-repo-check paradigm; no new paradigm, so no registry near-match.
- Coverage test is deterministic and dependency-light: parse `.gitignore` lines (strip comments,
  leading `/`, trailing `/`, skip `!` negations) and treat each as a glob (reusing `src/glob.rs`)
  against a representative path for each secret pattern. A heuristic, not git's full ignore
  engine - documented as such. Rationale: no subprocess, works offline, good enough for the
  common patterns.
- Tracked-secret detection runs `git ls-files`; on git failure it reports a note and adds no
  findings (no git -> nothing tracked), rather than failing closed, because the coverage half
  is the primary gate and a false block offline would be worse than a miss.
- Default tier: `block` (the user asked for ".env gitignored at all times"), configurable to
  `flag`/`off`. Default patterns cover .env family, common private keys, and credential files;
  `allow` exempts .env.example-style files from the tracked check.
- `intent` dimension: a new row in the swe-verify skill's rubric + `[verify.models] intent`.
  Model `sonnet` (intent reasoning needs more than mechanical). It is a judgment dimension the
  deterministic checker cannot cover, so it is never skipped by `skip_deterministically_confirmed`.

## Ambiguities

None blocking. The two heuristic choices (glob-based coverage vs git check-ignore; tracked-check
fail-open vs fail-closed) are recorded above; both are reasonable defaults and reversible.

## Affected concepts (registry)

New: `SecretsPolicy` (config + check) - recorded in concepts.toml. `intent` extends the existing
`VerificationSwarm` concept; not a new concept.

## Dependencies

None new. Uses std::process::Command (git ls-files) and the existing `src/glob.rs`.
