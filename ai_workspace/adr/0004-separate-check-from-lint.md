# ADR-0004: Separate the deterministic `check` from the tool-backed `lint`

Date: 2026-11-20
Status: accepted

## Context

Several rules (strong typing above all) are best enforced by mature external tools: `tsc`,
`mypy`, `ruff`, `clippy`, `go vet`, `gdlint`. But those tools are not always installed, are
slow, and emit output in varied formats. The deterministic checks the harness implements in
Rust, by contrast, are always available, fast, and self-contained. Mixing the two into one
command would make the core gate depend on an unpredictable external environment.

## Options considered

- **One `check` that also shells to linters** — fewest commands, but the always-available
  deterministic gate would then be only as reliable and fast as the slowest missing tool,
  and a developer without the tools installed would get inconsistent results.
- **Two commands (chosen)** — `check` runs only the deterministic, pure-Rust rules and is
  the blocking gate (git pre-commit, CI). `lint` runs whatever external linters are present,
  gated by project markers, and reports their findings as flags; missing tools are skipped,
  not failed.

## Decision

Keep `check` deterministic and dependency-free; put the external linter integration behind a
separate `lint` command whose findings are flags, never blocking.

## Consequences

The core gate stays fast and identical on every machine, which is what makes it safe to wire
into pre-commit everywhere. `lint` adds real tool-backed coverage (notably the typing rule)
when the tools exist, and degrades to a no-op when they do not. The cost is two commands
instead of one; a future wrapper can run both. Dogfooding paid off immediately: `lint` ran
clippy against the harness and surfaced real issues that were then fixed.
