// Rules for the approval view that do not depend on the page.

import type { CallPreview } from './types.ts';

/**
 * A key for a call as it was shown. The engine gives every preview a token
 * that changes whenever anything in it changes, so a call that comes back
 * with the same id but anything else different gets a new key, and its card
 * starts again from "not read yet".
 */
export function fingerprint(task: string, p: CallPreview): string {
  return JSON.stringify([task, p.call_id, p.preview]);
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
