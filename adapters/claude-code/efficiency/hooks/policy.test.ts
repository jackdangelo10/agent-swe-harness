/** Regression tests for role routing and non-renewable reasoning budgets. */
import { expect, test } from 'claude-code/testing';
import { leaseReasoning, newBudget, nextModel, readConfig, roleModel } from './policy';

const options = { routine_model: 'sonnet', cheap_model: 'haiku', reasoning_model: 'opus', max_agents: 4, concurrency: 2, worker_requests: 3, reasoning_requests: 2, repeated_reads: 3 };
const config = readConfig(options);

test('unknown roles do not inherit a premium model', () => {
  expect(roleModel('general-purpose', config)).toBe('sonnet');
  expect(roleModel('harness-efficiency:harness-reader', config)).toBe('haiku');
  expect(roleModel('harness-efficiency:harness-reasoner', config)).toBe('opus');
  expect(roleModel('harness-efficiency:harness-fable', config)).toBe('fable');
});

test('reasoning expires and cannot be renewed beyond the allowance', () => {
  const budget = newBudget('sonnet');
  leaseReasoning(budget, 2, 'opus', config);
  expect(nextModel(budget, false, config)).toBe('opus');
  expect(nextModel(budget, false, config)).toBe('opus');
  expect(nextModel(budget, false, config)).toBe('sonnet');
  expect(() => leaseReasoning(budget, 1, 'fable', config)).toThrow();
});

test('worker and reasoning limits stop rather than fabricate completion', () => {
  const routine = newBudget('haiku');
  for (let n = 0; n < 3; n += 1) nextModel(routine, true, config);
  expect(() => nextModel(routine, true, config)).toThrow();
  const reasoning = newBudget('opus');
  nextModel(reasoning, true, config);
  nextModel(reasoning, true, config);
  expect(() => nextModel(reasoning, true, config)).toThrow();
});

test('invalid limits fail before requests run', () => {
  expect(() => readConfig({ ...options, max_agents: 0 })).toThrow();
  expect(() => readConfig({ ...options, worker_requests: 1.5 })).toThrow();
  expect(() => readConfig({ ...options, routine_model: '' })).toThrow();
});
