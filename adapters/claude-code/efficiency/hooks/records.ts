/** Shared state location and filename encoding for efficiency records. */
export const STATE_ROOT = 'ai_workspace/efficiency';

/** Encode a native identity as one filesystem component. */
export function safeId(id: string): string {
  return encodeURIComponent(id).replace(/\./g, '%2E');
}
