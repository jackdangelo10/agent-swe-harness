# Brief: Model routing and context efficiency

Date: 2026-12-02
Status: resolved

## Understanding

Reduce the Claude usage consumed by projects using this harness. Reserve Opus and
Fable for difficult reasoning, use cheaper models for bounded routine work, avoid
model-driven waiting and repeated monitoring, and keep unrelated work out of a
growing conversation. Enforce controls wherever the client exposes a supported
mechanism, and distinguish those controls from instructions that remain advisory.

## Ambiguities

None. On 2026-12-02 the user approved implementing the native Claude Code plan
and making it part of init. This resolves the client and integration choices.

## Resolutions

- Claude Code is the target; ordinary Claude chats are outside this adapter.
- Install the native runtime mod automatically through init, preserving project
  customizations and reporting loading limitations accurately.
- Use explicit roles and bounded reasoning leases rather than an extra paid
  classifier or keyword guesses. The model chooses when to request reasoning;
  the runtime enforces model selection and lease limits.
- Use native plugin options for routing defaults and project overrides; keep
  verification settings in the existing VerifyConfig.
- Compaction is automatic at a configured threshold. Topic resets require a
  completed handoff and an explicit new-topic command; never erase work based
  only on inferred topic similarity. Non-terminal clients receive the handoff
  and native clear instructions where session replacement is unsupported.

## Options and tradeoffs

1. Native controls plus runtime mod: explicit worker models, tool/turn limits,
   smaller verification fan-out, spawn-time policy checks, compact context
   defaults, and short durable handoffs. Reuses the adapter and settings hooks;
   adds a mod's turn.step middleware for actual main/subagent request routing.
   Existing shell-based settings hooks alone cannot provide that routing.
2. Harness-owned controller: chooses a model for each bounded task and controls
   session lifecycle. Enables stronger dispatch enforcement but expands the
   product beyond the current adapter. Authentication/subscription compatibility
   must be verified before selecting an SDK or API execution path.

## Chosen approach

Implement the native adapter under ADR 0011. Reuse settings hooks and VerifyConfig;
add a project skills-directory runtime plugin with managed-file upgrade tracking.

Candidate policy for review: deterministic commands for execution and waiting;
Haiku for bounded extraction and summaries; Sonnet for routine implementation;
Opus/Fable for explicitly scoped difficult reasoning. Escalate on evidence of
need and return to the cheaper role after the reasoning result is recorded.
Avoid automatic downgrade of a task that still requires difficult reasoning.

## Affected concepts

Reuse Adapter, HookHandler, HarnessConfig, VerifyConfig, VerificationSwarm,
VerifyRun, Brief, and VerificationGate. The registry has no general task router
or session-lifecycle controller; any such new concept requires the architecture
decision above and a registry entry. Keep all required review dimensions covered
when reducing reviewer count.

## Findings

- `[verify]` currently permits 13 agents, with concurrency 4.
- The verification skill sends changed files and the diff to its reviewers and
  explicitly encourages spending dedicated agents and tokens.
- `harness-reviewer.md` omits `model`, so its model can inherit from its parent.
- Headless verification clusters choose their strongest configured model. A
  small review containing the abstraction dimension therefore chooses Opus.
- The model ranker recognizes Opus and Sonnet by substring; Fable falls into
  the lowest bucket. Routing must not silently mis-rank supported models.
- `run_claude` has no explicit turn or budget bounds and only describes its
  reviewer as tool-less in the prompt; it does not disable tools with CLI flags.
- There is no general session model, monitoring, or compaction policy.
- Locally installed Claude Code reports version 2.1.334.
- `run_clusters` caps agents by truncating the cluster list. Lowering max_agents
  can therefore omit required dimensions rather than regrouping their rubrics.
  A cost-control change must preserve complete coverage before recommending a
  lower cap. The seal currently aggregates returned verdicts rather than checking
  their IDs against the complete expected dimension set.

## Enforcement boundaries

- Native subagent definitions provide explicit model, tools, maxTurns, effort,
  and autoCompactWindow controls. Spawn-time hooks can inspect Agent inputs;
  validate resolved-model precedence rather than assuming a requested model is
  the model actually used. Subagents share the user's usage allowance.
- PreModelSwitch can allow, deny, or ask about a requested switch. It does not
  initiate a switch and does not accept updatedInput. Automatic routing of the
  main conversation needs a runtime mod or client/controller support, not just a
  settings-hook reminder.
- Further primary-documentation research found the native runtime-mod surface.
  A turn.step mod can change the model for an individual request and receives
  agentId for subagent requests. Alias resolution requires 2.1.309 or later;
  the installed 2.1.334 meets that requirement. agent.spawn can override a
  subagent's model. This makes the native option substantially stronger than
  plain settings hooks and removes the need for a separate launcher for routing.
  Validate support in the user's actual client and account policy before shipping.
- Switching models can forfeit a warm prompt cache and re-send a large context.
  Prefer bounded reasoning delegates and phase-level switches over per-tool
  model churn.
- The local CLI exposes --autocompact with a 100K minimum. A 100K-200K policy is
  a candidate to measure, not a guaranteed optimal threshold. Compaction retains
  summaries; a fresh session for unrelated work should follow a durable handoff.
- Scripts or background processes can wait without repeated model requests.
  A model-driven polling loop still spends usage even if its model is cheaper.
- The installed CLI describes --max-budget-usd as an API-spend bound for print
  mode; it is not a direct weekly subscription-quota control.

## Dependencies

No dependency additions or upgrades proposed yet. No paid model calls made.
Current primary documentation checked on 2026-12-02:

- https://code.claude.com/docs/en/costs
- https://code.claude.com/docs/en/model-config
- https://code.claude.com/docs/en/sub-agents
- https://code.claude.com/docs/en/hooks
- https://code.claude.com/docs/en/plugins/mods/overview
- https://code.claude.com/docs/en/plugins/mods/events
- https://code.claude.com/docs/en/plugins/mods/api

Documented native controls include per-agent models and maxTurns, configurable
auto-compaction windows, PreToolUse input updates, and model-switch hooks.
Validate exact behavior and compatibility before implementing each control.
Subscription quota is not interchangeable with API dollar estimates; do not
claim a dollar budget enforces a percentage of weekly subscription allowance.
