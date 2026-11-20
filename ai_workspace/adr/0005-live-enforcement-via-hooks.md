# ADR-0005: Live enforcement via Claude Code hooks, not a wrapper process

Date: 2026-11-20
Status: accepted

## Context

The harness started as a deterministic CLI (`swe-harness check`) plus generated rule docs.
That is a linter: it only runs when someone remembers to run it, so the engineering
principles remain advice. The actual goal is a harness *around* the agent that forces it to
spend agents and tokens verifying its own work before a task can finish. That requires
intercepting the agent loop in real time, which a standalone CLI cannot do on its own.

## Options considered

- **Keep the CLI only, rely on git pre-commit.** Simplest and fully portable, but enforcement
  lands at commit time, long after the agent has moved on, and never forces the agent to
  verify its reasoning — only to pass mechanical checks. Rejected as insufficient for the
  goal.
- **An agent-agnostic wrapper/proxy process** that sits in front of any agent and intercepts
  every action. Most powerful and uniform across Claude Code / Codex / Antigravity, but a
  large build, brittle against each agent's evolving I/O, and it duplicates orchestration the
  host already does. Deferred: too much surface area for the first live version.
- **Native Claude Code hooks (chosen)** — `PostToolUse`, `Stop`, and `SessionStart` hooks
  that invoke the same `swe-harness` binary, plus a `swe-verify` skill that fans out one
  verification agent per principle. The `Stop` hook is the forcing function: it refuses to
  let the turn end until a sealed, passing verdict record exists for the current change set.

## Decision

Build the live layer on Claude Code's hook system, driven by the existing binary, with the
`Stop` gate as the enforcement point and a per-principle verification swarm (a skill) as the
work it forces. Keep the deterministic `check` as the cheap substrate and the gate's
bookkeeping. Other agents keep the portable surface (generated rule docs + git pre-commit)
until a wrapper is justified.

## Consequences

- **Extensibility.** Adding a principle is a new dimension in the `swe-verify` skill and,
  optionally, a deterministic checker — no change to the gate. Adding a hook event is one
  handler arm behind the existing `hook` subcommand. The gate keys on a content fingerprint,
  so it is agent- and editor-independent; only the thin hook wiring is Claude Code-specific.
- **Scale/cost.** Max fan-out is ~13 agents per change, so each dimension runs on the
  cheapest capable model (≈9 Haiku / 3 Sonnet / 1 Opus). Spending frontier tokens on
  mechanical checks is the waste the harness exists to prevent.
- **Portability gap (accepted).** The forcing `Stop` gate exists only on Claude Code for now;
  Codex/Antigravity get prevention (rule docs) and the commit-time backstop, not live
  turn-end enforcement. Revisit the wrapper/proxy option if that gap matters.
- **Honest limit.** The gate channels the honest path and makes skipping verification
  impossible, but cannot stop an agent that fabricates verdicts. It is a forcing function,
  not a proof.
