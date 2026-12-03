/** Enforce native model routing, delegation limits, and request accounting. */
import type { EngineInterface, Register, TurnStepChunk, TurnStepInput, TurnStepResult } from 'claude-code';
import { leaseReasoning, newBudget, nextModel, readConfig, roleModel } from './policy';
import type { LoopBudget, PolicyConfig } from './policy';
import { initializeLifecycle, registerLifecycle } from './lifecycle';
import { STATE_ROOT, safeId } from './records';

/** Identify the main loop without colliding with native subagent IDs. */
const MAIN = 'main';
/** Explain the enforced policy once, without repeating it after every tool. */
const GUIDANCE = `Harness efficiency is active. Routine work uses Sonnet and bounded extraction uses Haiku.
Use harness-reader for searches and summaries; harness-reasoner or harness-fable for difficult reasoning.
Pass focused evidence, not the entire conversation. Workers cannot create more workers.
For difficult reasoning in this conversation, call HarnessReasoning with action=begin, a reason,
model=opus or fable, and a small request count; call action=end when done. The lease expires automatically.
Run commands once and use background completion notifications. Do not repeatedly poll or create waiting agents.
Before changing topics, call HarnessHandoff with decisions, changed paths, validation, and outstanding work.
The user can then run /harness-new-topic. Never clear unfinished work based on a guessed topic change.`;

/** Produce a visible budget/error stop without claiming the requested work succeeded. */
async function* stopRequest(event: TurnStepInput, reason: string): AsyncGenerator<TurnStepChunk, TurnStepResult> {
  const answer = `Harness efficiency stopped this request: ${reason}`;
  yield { kind: 'text', index: 0, text: answer };
  yield { kind: 'stop', stopReason: 'end_turn', usage: null };
  return { turnId: event.turnId, index: event.index, answer, toolUses: [], stopReason: 'end_turn', usage: null };
}

/** Keep telemetry failures visible without replaying an already completed model request. */
async function audit($: EngineInterface, event: TurnStepInput, selected: string, result: TurnStepResult): Promise<void> {
  try {
    const session = safeId(await $.session.id());
    const path = `${STATE_ROOT}/usage/${session}/${safeId(event.turnId)}-${safeId(event.agentId ?? MAIN)}-${event.index}.json`;
    await $.fs.write(path, JSON.stringify({ selected, actual: result.usage?.model ?? null, usage: result.usage, agent: event.agentId ?? MAIN, request: event.index }));
  } catch (error) {
    $.ui.log(`Efficiency usage record failed: ${String(error)}`);
  }
}

/** Install runtime middleware; native permissions remain downstream of tool guards. */
export const register: Register = (on, options) => {
  // Invalid options leave a disabled policy; every request is stopped visibly.
  let config: PolicyConfig = { routine: '', cheap: '', reasoning: '', maxAgents: 0, concurrency: 0, workerRequests: 0, reasoningRequests: 0, repeatedReads: 0 };
  let configurationError = '';
  try {
    config = readConfig(options);
  } catch (error) {
    configurationError = `Invalid efficiency configuration: ${String(error)}`;
  }
  const budgets = new Map<string, LoopBudget>();
  const reads = new Map<string, { key: string; count: number }>();
  let spawned = 0;
  let pending = 0;
  registerLifecycle(on, () => ({ active: !configurationError, config, spawned, configurationError }));

  /** Return the budget for one loop, defaulting unknown workers to routine execution. */
  function budgetFor(id: string): LoopBudget {
    let budget = budgets.get(id);
    if (!budget) {
      budget = newBudget(config.routine);
      budgets.set(id, budget);
    }
    return budget;
  }

  on('session.start', async ($, event, next) => {
    // Verify the host and register the explicit reasoning tool before the first request.
    await initializeLifecycle($);
    const version = (await $.session.version()).version;
    const match = /^(\d+)\.(\d+)\.(\d+)/.exec(version);
    if (!match || Number(match[1]) < 2 || (Number(match[1]) === 2 && (Number(match[2]) < 1 || (Number(match[2]) === 1 && Number(match[3]) < 334)))) {
      configurationError = 'This plugin requires Claude Code 2.1.334 or newer.';
    }
    await $.tool.register({ name: 'HarnessReasoning', isDeferred: false,
      description: 'Begin or end a bounded Opus/Fable reasoning phase. Requires a concrete reason; routine work resumes after the lease.',
      inputSchema: { type: 'object', properties: { action: { enum: ['begin', 'end'] }, model: { enum: ['opus', 'fable'] }, requests: { type: 'integer', minimum: 1 }, reason: { type: 'string' } }, required: ['action'], additionalProperties: false } });
    $.ui.log(configurationError || 'Harness efficiency active: role routing, bounded workers, and usage accounting. /harness-status');
    return next(event);
  });

  on('prompt.context', async ($, event, next) => {
    // A stable startup note preserves cache reuse across turns.
    const context = await next(event);
    return { ...context, blocks: [...context.blocks, { name: 'harness-efficiency', text: GUIDANCE }] };
  });

  on('turn.start', async ($, event, next) => {
    const id = event.agentId ?? MAIN;
    reads.delete(id);
    if (!event.agentId) {
      spawned = 0;
      budgets.set(MAIN, newBudget(config.routine));
    } else if (!budgets.has(id)) {
      const agent = (await $.agent.list()).find(item => item.id === id);
      budgets.set(id, newBudget(roleModel(agent?.type ?? '', config)));
    }
    return next(event);
  });

  on('agent.spawn', async ($, event, next) => {
    if (configurationError) return { deny: configurationError };
    if (event.fork || event.isTeammate || event.workflow) return { deny: 'Use a bounded local worker; forks, teams, and workflow agents bypass this policy scope.' };
    if (event.parentAgentId) return { deny: 'Workers must return findings to the parent instead of spawning more workers.' };
    if (spawned >= config.maxAgents) return { deny: 'Worker limit reached for this turn. Reuse existing findings or finish in the main conversation.' };
    // Reserve before awaiting to make simultaneous spawn checks share the same cap.
    spawned += 1;
    pending += 1;
    try {
      const active = (await $.agent.list()).filter(agent => agent.status === 'running').length;
      if (active + pending > config.concurrency) return { deny: 'Concurrent worker limit reached. Wait for a completion notification.' };
      const selected = roleModel(event.subagentType, config);
      const result = await next(event.resume ? event : { ...event, model: selected });
      if (!result.deny && result.agentId && !budgets.has(result.agentId)) budgets.set(result.agentId, newBudget(selected));
      return result;
    } finally {
      pending -= 1;
    }
  }).catch(() => ({ deny: 'Efficiency spawn guard failed; no worker was started by this guard.' }));

  on('tool.run', { tool: /^(?:mcp__harness-efficiency__)?HarnessReasoning$/ }, async ($, event) => {
    const input = event as unknown as Record<string, unknown>;
    const budget = budgetFor(event.agentId ?? MAIN);
    if (input.action === 'end') {
      budget.lease = 0;
      return { result: 'Reasoning lease ended; the next request uses the role model.' };
    }
    if (input.action !== 'begin' || typeof input.reason !== 'string' || !input.reason.trim()
      || (input.model !== 'opus' && input.model !== 'fable') || typeof input.requests !== 'number') {
      return { deny: 'Supply action=begin, model=opus|fable, requests, and a concrete reason.' };
    }
    try {
      leaseReasoning(budget, input.requests, input.model, config);
      $.ui.log(`Reasoning lease: ${input.model}, ${input.requests} request(s).`);
      return { result: 'Reasoning lease granted. End it when the decision is recorded.' };
    } catch (error) {
      return { deny: String(error) };
    }
  });

  on('tool.call', async ($, event, next) => {
    const id = event.agentId ?? MAIN;
    // Bound consecutive identical reads, without misclassifying arbitrary shell commands.
    if (event.tool === 'Read' || String(event.tool) === 'TaskOutput') {
      const input = event as unknown as Record<string, unknown>;
      const key = JSON.stringify([event.tool, input.file_path, input.offset, input.limit, input.task_id]);
      const previous = reads.get(id);
      const count = previous?.key === key ? previous.count + 1 : 1;
      reads.set(id, { key, count });
      if (count > config.repeatedReads) return { deny: 'Repeated identical read limit reached. Wait for completion or use a targeted new query.' };
    } else {
      reads.delete(id);
    }
    return next(event);
  }).catch(() => ({ deny: 'Efficiency tool guard failed. The call was not approved by this guard.' }));

  on('turn.step', async function* ($, event, next) {
    if (configurationError) return yield* stopRequest(event, configurationError);
    let selected: string;
    try {
      selected = nextModel(budgetFor(event.agentId ?? MAIN), Boolean(event.agentId), config);
    } catch (error) {
      return yield* stopRequest(event, String(error));
    }
    const result = yield* next({ ...event, model: selected });
    await audit($, event, selected, result);
    return result;
  }).catch(async function* ($, event) {
    return yield* stopRequest(event, 'Routing failed. No fallback to an uncontrolled model was requested.');
  });

};
