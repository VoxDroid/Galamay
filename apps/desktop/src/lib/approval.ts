// Rules for the approval view that do not depend on the page.

import type { CallPreview } from './types.ts';

/**
 * A key for a call as it was shown: every field, in a fixed order. Two
 * previews with the same key are the same request; a call that comes back
 * with the same id but anything else changed gets a new key, so its card
 * starts again from "not read yet".
 */
export function fingerprint(task: string, p: CallPreview): string {
  return JSON.stringify([
    task,
    p.call_id,
    p.tool,
    p.summary,
    p.risk,
    p.reversible,
    p.reason,
    p.effects.map((e) => [e.op, e.path ?? null, e.from ?? null, e.to ?? null]),
  ]);
}

/** Deletes and overwrites need a deliberate press and hold. */
export function needsHold(calls: readonly CallPreview[]): boolean {
  return calls.some((c) => c.risk !== 'write');
}

/**
 * "Allow for the rest of this task" is only for writes: deletes and
 * overwrites ask every time whatever was remembered (protocol section 7).
 */
export function canRememberForTask(calls: readonly CallPreview[]): boolean {
  return calls.length > 0 && calls.every((c) => c.risk === 'write');
}

/** How long decision buttons stay locked after a request appears, in ms. */
export const ARM_DELAY_MS = 700;
