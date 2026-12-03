/** Durable handoffs and explicit context transitions through native commands. */
import type { EngineInterface, On } from 'claude-code';
import { STATE_ROOT, safeId } from './records';

/** Register context controls; a failed save never clears the conversation. */
export function registerLifecycle(on: On, status: () => Record<string, unknown>): void {
  let handoff: { path: string; summary: string; complete: boolean } | undefined;

  on('turn.start', { turnId: /./ }, async ($, event, next) => {
    if (!event.agentId) handoff = undefined;
    return next(event);
  });

  on('tool.run', { tool: /^(?:mcp__harness-efficiency__)?HarnessHandoff$/ }, async ($, event) => {
    if (event.agentId) return { deny: 'The main conversation must save the final handoff.' };
    const input = event as unknown as Record<string, unknown>;
    if (typeof input.summary !== 'string' || !input.summary.trim() || input.summary.length > 12000 || typeof input.complete !== 'boolean') {
      return { deny: 'Provide a concise summary and a boolean complete flag.' };
    }
    const path = `${STATE_ROOT}/handoffs/${safeId(await $.session.id())}.md`;
    await $.fs.write(path, `# Task handoff\n\n${input.summary}\n`);
    handoff = { path, summary: input.summary, complete: input.complete };
    return { result: `Saved ${path}. ${input.complete ? 'The user may run /harness-new-topic.' : 'Outstanding work remains; context will be retained.'}` };
  }).catch(() => ({ deny: 'Handoff save failed. Keep the current context and retry.' }));

  on('tool.call', { tool: /^(Edit|Write|MultiEdit|NotebookEdit|Bash|PowerShell|Agent)$/ }, async ($, event, next) => {
    // Any subsequent mutation or delegated work makes the saved completion stale.
    handoff = undefined;
    return next(event);
  });

  on('command.run', { command: 'harness-status' }, async () => ({ text: JSON.stringify({ ...status() }, null, 2) }));
  on('command.run', { command: 'harness-compact' }, async ($) => {
    const result = await $.session.compact({ instructions: 'Preserve user constraints, decisions, changed file paths, test results, unresolved questions, and remaining work. Omit repetitive logs and completed exploration.' });
    return { text: 'skip' in result ? `Compaction skipped: ${result.skip}` : 'Context compacted; decisions and remaining work retained.' };
  });
  on('command.run', { command: 'harness-new-topic' }, async ($, event) => {
    if (!handoff?.complete) return { text: 'Save a completed HarnessHandoff first. The conversation was retained.' };
    if ((await $.agent.list()).some(agent => agent.status === 'running')) return { text: 'A worker is still running. Wait for completion before changing topics.' };
    if (!(await $.session.surfaces()).includes('terminal')) {
      return { text: `Handoff saved at ${handoff.path}. This client cannot replace the session through the plugin; use its native new-chat control.` };
    }
    const note = `Previous completed task is recorded in ${handoff.path}. Read it only if needed.${event.args ? `\nNew topic: ${event.args}` : ''}`;
    const result = await $.session.load({ messages: [{ role: 'user', text: note, toolUses: [] }] });
    if (result.skip) return { text: `Topic change skipped: ${result.skip}` };
    handoff = undefined;
    return { text: 'Started a fresh context with a reference to the saved handoff.' };
  }).catch(() => ({ text: 'Topic change failed. The saved handoff is still available; check the current session before continuing.' }));
}

/** Register native controls before the first model request. */
export async function initializeLifecycle($: EngineInterface): Promise<void> {
    await $.tool.register({ name: 'HarnessHandoff', isDeferred: false,
      description: 'Save decisions, changed paths, tests, and outstanding work before a topic transition. Mark complete only when the task is complete.',
      inputSchema: { type: 'object', properties: { summary: { type: 'string', minLength: 1, maxLength: 12000 }, complete: { type: 'boolean' } }, required: ['summary', 'complete'], additionalProperties: false } });
    await $.command.register({ name: 'harness-status', description: 'Show the active routing policy and request limits.' });
    await $.command.register({ name: 'harness-compact', description: 'Compact context while retaining decisions and outstanding work.' });
    await $.command.register({ name: 'harness-new-topic', description: 'Start fresh after a saved, completed handoff.', argumentHint: '[new topic]' });
}
