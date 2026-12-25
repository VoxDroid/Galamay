/**
 * A message of Galamay's that meets a busy chat is never typed over it:
 * while the AI is replying, or the message box holds text (the user is
 * typing, or left something there), Galamay waits a few seconds for the chat
 * to be free for a moment, and otherwise answers `chat_busy`. The app sends
 * the same text again about two seconds later, for as long as it takes, and
 * never counts a `chat_busy` as a failure (protocol section 9, "Delivery"):
 * its resend is the retry loop, so no hold here outlasts its 30 second wait.
 *
 * One held send per task: a newer send of the same task takes the place of
 * a held one, which is answered `chat_busy` untyped, so two are never typed.
 */
import { ATTACH_WORDS } from '../background/attachments.ts';

/** The answers of a send that mean "the chat is busy now". */
export const HOLD_ERRORS: ReadonlySet<string> = new Set(['provider_busy', 'composer_not_empty', 'composer_changed']);
/** The answer for a send that was not typed because the chat was busy; the app sends it again. */
export const CHAT_BUSY = 'chat_busy';

/** The longest one send is held before `chat_busy` (well inside the app's 30 s). */
export const HOLD_MAX_MS = 4000;
/** How long the chat must stay free before Galamay types: the page may start a reply right after the user's message. */
export const FREE_FOR_MS = 1500;
export const HOLD_POLL_MS = 250;

export type HoldResult = { ok: true } | { ok: false; error: string };

/** Why a page file may not be attached now: a message of Galamay's is held for the chat (`held`) or waits to be typed again (`retrying`), and would take the file with it. */
export function attachRefusal(held: number, retrying: boolean): string | null {
  return held > 0 || retrying ? ATTACH_WORDS.waiting : null;
}

export interface HoldTarget {
  /** Types and sends the message once. */
  send(): Promise<HoldResult>;
  /** The chat is free for it now. */
  isFree(): boolean;
  /** Held from now (`true`), or no longer (`false`). */
  held(on: boolean): void;
}

const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * One attempt: sends at once if it can; when the chat is busy, waits up to
 * `maxMs` for it to be free for `FREE_FOR_MS` and sends once more, else
 * answers `chat_busy`. `cancelled`: a newer send of the task came; nothing
 * more is typed.
 */
export async function sendWhenFree(t: HoldTarget, maxMs = HOLD_MAX_MS, cancelled: () => boolean = () => false): Promise<HoldResult> {
  const first = await t.send();
  if (first.ok || !HOLD_ERRORS.has(first.error)) return first;
  const end = Date.now() + maxMs;
  t.held(true);
  try {
    let freeSince: number | null = null;
    while (Date.now() < end && !cancelled()) {
      const now = Date.now();
      if (t.isFree()) freeSince ??= now;
      else freeSince = null;
      if (freeSince !== null && now - freeSince >= FREE_FOR_MS) break;
      await sleep(HOLD_POLL_MS);
    }
    if (cancelled() || Date.now() >= end) return { ok: false, error: CHAT_BUSY };
  } finally {
    t.held(false);
  }
  const again = await t.send();
  return !again.ok && HOLD_ERRORS.has(again.error) ? { ok: false, error: CHAT_BUSY } : again;
}

/** The held sends of a page, one per task. */
export class Holds {
  private readonly byTask = new Map<string, { key: string; cancelled: boolean }>();

  /** The user stopped the work here: what is held is let go untyped. */
  letGo(): void {
    for (const h of this.byTask.values()) h.cancelled = true;
  }

  /** Delivers send `key` of `task`; a held send of the same task with another key is let go untyped. */
  async deliver(task: string, key: string, t: HoldTarget, maxMs = HOLD_MAX_MS): Promise<HoldResult> {
    const before = this.byTask.get(task);
    if (before !== undefined && before.key !== key) before.cancelled = true;
    const mine = { key, cancelled: false };
    this.byTask.set(task, mine);
    try {
      return await sendWhenFree(t, maxMs, () => mine.cancelled);
    } finally {
      if (this.byTask.get(task) === mine) this.byTask.delete(task);
    }
  }
}
