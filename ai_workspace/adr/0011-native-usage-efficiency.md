# ADR-0011: Native model routing and bounded context

Date: 2026-12-02
Status: accepted

## Context

The user exhausts Claude subscription usage on routine execution, large contexts,
and reviewer fan-out. They approved making efficiency enforcement part of init.
Existing shell hooks cannot change the model of a request. Claude Code runtime
mods support turn.step and agent.spawn interception, with typed, testable APIs.

## Options considered

- Instructions alone: portable but cannot enforce the model that executes.
- A new launcher/controller: stronger ownership of sessions, but changes the
  user's workflow and duplicates the native client's lifecycle machinery.
- Native runtime plugin: preserves normal Claude Code use and applies models
  before requests run. Requires a compatible client and workspace trust.

## Decision

Install a project skills-directory plugin through init, enabled by default.
Use native plugin options as the canonical routing defaults; project users can
override them through Claude settings. Keep reviewer sizing in VerifyConfig.
Choose models by explicit role, with a bounded main-thread reasoning lease and
dedicated reasoning delegates. Do not add a paid task classifier. Default main
and general implementation work to Sonnet, bounded extraction to Haiku, and
reasoning to Opus with Fable available explicitly. Reset leases at turn boundaries.

Enforce agent count, nesting, and request budgets in the plugin; report exhaustion
without fabricating results. Prefer background execution and completion events;
limit repeated identical status reads rather than attempting to parse arbitrary
shell commands as reasoning. Log actual request usage and selected models without
copying prompts or tool output. Retain native permission checks.

Use native autoCompactWindow defaults and durable handoffs for topic transitions.
Never automatically clear on a heuristic topic classification. Provide a new-topic
command after a handoff; respect the client API's terminal-only replacement limit.

Use Claude Code's `attribution.commit` and `attribution.pr` settings to suppress
default commit and pull request attribution when absent. Set `attribution.sessionUrl`
to false when absent. Preserve explicit project choices and track these defaults
with the same reversible ownership state as other settings installed by init.

Track installer-owned asset contents under ai_workspace/efficiency so rerunning
init updates unmodified assets and preserves modified files. Do not overwrite
existing model or context settings. Report installed/validated versus active
separately; only the loaded runtime can confirm activation. Unsupported or blocked
clients keep the existing engineering checks and receive a visible limitation.

Reduce verification defaults and regroup all dimensions under a cap. Validate
complete verdict coverage before sealing; Fable must not rank below Haiku.

## Consequences

No external runtime dependency, marketplace, API key, or paid model call is needed
to install or test this feature. Plugin source remains in the Claude adapter;
Rust owns installation and the existing verification gate. Native client types
are fetched for development validation under ai_workspace, not vendored as source.
The policy enforces execution choices, not the correctness of task classification
or a guaranteed percentage of weekly subscription allowance. Project plugins load
from the primary directory after trust and may be disabled by organization policy.

Reference: https://code.claude.com/docs/en/plugins/mods/events
Reference: https://code.claude.com/docs/en/plugins/loading
