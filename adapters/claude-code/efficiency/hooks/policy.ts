/** Pure routing decisions and bounded per-turn efficiency state. */
import type { PluginOptions } from 'claude-code';

/** Models and request limits supplied by the native plugin manifest. */
export interface PolicyConfig {
  routine: string;
  cheap: string;
  reasoning: string;
  maxAgents: number;
  concurrency: number;
  workerRequests: number;
  reasoningRequests: number;
  repeatedReads: number;
}

/** A loop's request budget; leases never reset the premium allowance. */
export interface LoopBudget {
  model: string;
  requests: number;
  premiumUsed: number;
  lease: number;
  leaseModel: string;
}

/** Validate native configuration instead of silently accepting a broken policy. */
export function readConfig(options: PluginOptions): PolicyConfig {
  return {
    routine: modelOption(options, 'routine_model'),
    cheap: modelOption(options, 'cheap_model'),
    reasoning: modelOption(options, 'reasoning_model'),
    maxAgents: numberOption(options, 'max_agents'),
    concurrency: numberOption(options, 'concurrency'),
    workerRequests: numberOption(options, 'worker_requests'),
    reasoningRequests: numberOption(options, 'reasoning_requests'),
    repeatedReads: numberOption(options, 'repeated_reads'),
  };
}

/** Read a configured model name; aliases and provider-specific IDs are accepted. */
function modelOption(options: PluginOptions, key: string): string {
  const value = options[key];
  if (typeof value !== 'string' || !value.trim()) throw new Error(`Missing model option: ${key}`);
  return value;
}

/** Read a positive integral request/count limit. */
function numberOption(options: PluginOptions, key: string): number {
  const value = options[key];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 1) {
    throw new Error(`Expected a positive integer: ${key}`);
  }
  return value;
}

/** Route declared roles; unknown workers receive the routine model. */
export function roleModel(role: string, config: PolicyConfig): string {
  const name = role.split(':').pop();
  if (name === 'Explore' || name === 'harness-reader') return config.cheap;
  if (name === 'Plan' || name === 'harness-reasoner') return config.reasoning;
  if (name === 'harness-fable') return 'fable';
  return config.routine;
}

/** Start a loop without inheriting an expensive parent model. */
export function newBudget(model: string): LoopBudget {
  return { model, requests: 0, premiumUsed: 0, lease: 0, leaseModel: model };
}

/** Reserve a reasoning phase from the remaining premium allowance. */
export function leaseReasoning(budget: LoopBudget, requests: number, model: string, config: PolicyConfig): void {
  if (!Number.isSafeInteger(requests) || requests < 1 || requests > config.reasoningRequests - budget.premiumUsed) {
    throw new Error('Reasoning allowance exhausted or requested lease exceeds the remaining allowance.');
  }
  budget.lease = requests;
  budget.leaseModel = model;
}

/** Select and charge one request; a reasoning worker stops instead of silently degrading. */
export function nextModel(budget: LoopBudget, worker: boolean, config: PolicyConfig): string {
  if (worker && budget.requests >= config.workerRequests) throw new Error('Worker request budget exhausted. Return the current findings to the parent.');
  const model = budget.lease > 0 ? budget.leaseModel : budget.model;
  const premium = model !== config.routine && model !== config.cheap;
  if (premium && budget.premiumUsed >= config.reasoningRequests) throw new Error('Reasoning request budget exhausted. Preserve findings before continuing.');
  budget.requests += 1;
  if (premium) budget.premiumUsed += 1;
  if (budget.lease > 0) budget.lease -= 1;
  return model;
}
