/** Native middleware tests with all model requests replaced by in-memory responses. */
import { expect, test } from 'claude-code/testing';
import type { TurnStepResult } from 'claude-code';

/** Make a no-cost synthetic provider response for routing tests. */
function response(turnId: string, index: number, model: string): TurnStepResult {
  return { turnId, index, answer: 'test response', toolUses: [], stopReason: 'end_turn', usage: { model, input_tokens: 1, output_tokens: 1, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 } };
}

test('main request is rewritten before the provider sees it', async ($, on) => {
  const seen: string[] = [];
  on('turn.start', async ($, event) => ({ turnId: event.turnId }));
  on('session.id', async () => ({ value: 'test-session' }));
  on('ui.log', async () => ({ value: undefined }));
  on('turn.step', async function* ($, event) {
    seen.push(event.model);
    return response(event.turnId, event.index, event.model);
  });
  on('fs.write', async () => ({ value: undefined }));
  await $.turn.start({ text: 'Implement a local change', turnId: 'main-1' });
  for await (const chunk of $.turn.step({ turnId: 'main-1', index: 0, model: 'fable', messageCount: 1 })) {
    expect(chunk).toBeDefined();
  }
  expect(seen).toEqual(['sonnet']);
});

test('reasoning tool changes only the leased requests', async ($, on) => {
  const seen: string[] = [];
  on('turn.start', async ($, event) => ({ turnId: event.turnId }));
  on('session.id', async () => ({ value: 'test-session' }));
  on('ui.log', async () => ({ value: undefined }));
  on('turn.step', async function* ($, event) {
    seen.push(event.model);
    return response(event.turnId, event.index, event.model);
  });
  on('fs.write', async () => ({ value: undefined }));
  await $.turn.start({ text: 'Resolve architecture', turnId: 'reason-1' });
  const lease = await $.tool.run({ tool: 'mcp__harness-efficiency__HarnessReasoning', tool_use_id: 'lease', action: 'begin', model: 'opus', requests: 1, reason: 'Resolve incompatible ownership models.' });
  expect(lease.deny).toBeUndefined();
  for (let index = 0; index < 2; index += 1) {
    for await (const chunk of $.turn.step({ turnId: 'reason-1', index, model: 'fable', messageCount: 1 })) {
      expect(chunk).toBeDefined();
    }
  }
  expect(seen).toEqual(['opus', 'sonnet']);
});
