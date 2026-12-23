/**
 * A send again after a short speed limit.
 *
 * Some sites refuse a message that comes too soon after the one before it and
 * say so with a notice (DeepSeek "Messages too frequent", OpenRouter "Rate
 * limit exceeded"). The notice passes: a person would wait a little and send
 * again. A spec marks such a notice with `states.messageCapText.retry`; a
 * quota (Mistral, Claude, ChatGPT) has no such mark and is never tried again.
 *
 * When the notice shows within `RECENT_MS` of a message Galamay itself sent
 * (a result), Galamay waits (the spec's `afterMs`, doubled with each try, at
 * most `times` tries) and then types the same message again, but only when
 * the page no longer shows the notice, or the site offers its own enabled
 * retry control (`retry.control`), or the spec says the notice stays in the
 * refused message's row (`retry.whileShown`). It never presses a control. Nothing is
 * sent again when a reply came for the message, when a reply is being written,
 * when the user spoke, or when the page shows anything else that holds a
 * message back (a bot check, a sign-in). After the last try the page's state
 * is `message_cap`, as before.
 *
 * While it waits the chip and the side panel are told how long (`waiting`),
 * and the page's state is shown as working, not as needing the user.
 */
import type { SendResult } from './adapter.ts';

/** A message of Galamay's counts for a limit notice that shows up within this long after it went out. */
export const RECENT_MS = 30_000;

/** How often a send again looks whether the user's page file has gone. */
export const FILE_WAIT_MS = 2000;

/** What the page's adapter gives the controller. */
export interface CapRetryPage {
  /** The spec's rule: first wait in ms and most tries; null for a site whose limit is no short one. */
  capRetry(): { afterMs: number; times: number; whileShown: boolean } | null;
  capSituation(): 'cap' | 'clear' | 'other';
  capRetryOffered(): boolean;
  /** A page file of the user's may be in the message box: nothing is typed again until it is gone. */
  pageFileWaiting(): boolean;
  send(text: string, key: string | null, files: readonly File[], resend: boolean): Promise<SendResult>;
}

/** The wait the page is in: when it ends (ms since 1970), which try it is, and how many there are. */
export interface Waiting {
  at: number;
  attempt: number;
  of: number;
}

export interface CapRetryHooks {
  /** The wait began or went on to the next try, or (null) there is no wait any more. */
  waiting(w: Waiting | null): void;
}

/** A message of Galamay's that went out, to be typed again if it was refused for a speed limit. */
export interface OwnMessage {
  text: string;
  key: string | null;
  files: readonly File[];
}

export class CapRetry {
  private own: (OwnMessage & { at: number }) | null = null;
  private replied = false;
  private tries = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private waiting: Waiting | null = null;
  /** A message is being typed again. */
  private sending = false;

  constructor(
    private readonly page: CapRetryPage,
    private readonly hooks: CapRetryHooks,
    private readonly now: () => number = Date.now,
  ) {}

  /** Whether the controller is waiting to send again (or typing the message again): the page's `message_cap` is then shown as work in progress. */
  holding(): boolean {
    return this.waiting !== null || this.sending;
  }

  /** A message of Galamay's went out (the result of a call, not a message sent again here). */
  sent(m: OwnMessage): void {
    this.stop();
    this.own = { ...m, at: this.now() };
    this.replied = false;
    this.tries = 0;
    // The site may have refused it before the send was answered: that state change came while nothing was kept.
    if (this.page.capSituation() === 'cap') this.state('message_cap');
  }

  /** The AI's reply to the last message came. Nothing is sent again. */
  replyCame(): void {
    this.replied = true;
    this.stop();
  }

  /** The user spoke in the chat, or the chat is another one: the message is not Galamay's to send again. */
  forget(): void {
    this.stop();
    this.own = null;
    this.tries = 0;
  }

  /** The page's state changed. A limit notice right after a message of Galamay's starts the wait. */
  state(state: string): void {
    if (state !== 'message_cap') return;
    if (this.holding() || this.own === null || this.replied) return;
    if (this.now() - this.own.at > RECENT_MS) return;
    this.begin();
  }

  dispose(): void {
    this.stop();
    this.own = null;
  }

  private begin(): void {
    const rule = this.page.capRetry();
    if (rule === null || this.tries >= rule.times) return;
    this.tries++;
    const delay = rule.afterMs * 2 ** (this.tries - 1);
    this.waiting = { at: this.now() + delay, attempt: this.tries, of: rule.times };
    this.timer = setTimeout(() => void this.fire(), delay);
    this.hooks.waiting(this.waiting);
  }

  private stop(): void {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
    const was = this.waiting !== null;
    this.waiting = null;
    if (was) this.hooks.waiting(null);
  }

  private async fire(): Promise<void> {
    this.timer = null;
    const own = this.own;
    const rule = this.page.capRetry();
    if (own === null || this.replied || rule === null) return this.stop();
    if (this.page.pageFileWaiting()) {
      // Waits, and uses up no try.
      this.timer = setTimeout(() => void this.fire(), FILE_WAIT_MS);
      return;
    }
    const seen = this.page.capSituation();
    if (seen === 'other') return this.stop();
    if (seen === 'cap' && !rule.whileShown && !this.page.capRetryOffered()) {
      // The notice is still there and the site offers nothing: the next try, or the end.
      // (With `whileShown` the notice stays in the refused message's row, so it is typed again at once.)
      this.waiting = null;
      if (this.tries >= rule.times) return this.endWaiting();
      return this.begin();
    }
    // The wait is over; the message is being typed again, shown as work until the page says otherwise.
    this.sending = true;
    this.waiting = null;
    let result: SendResult;
    try {
      result = await this.page.send(own.text, own.key, own.files, true);
    } catch {
      result = { ok: false, error: 'send_failed' };
    }
    this.sending = false;
    // Read through a function: a reply may have come while the message was typed, which narrowing does not see.
    if (this.own !== own || this.hasReplied()) return this.endWaiting();
    if (!result.ok) {
      this.own = null;
      return this.endWaiting();
    }
    this.own = { ...own, at: this.now() };
    // The notice may have shown again while the message was being typed (its state change was passed over then).
    if (this.page.capSituation() === 'cap' && this.tries < rule.times) return this.begin();
    this.endWaiting();
  }

  private hasReplied(): boolean {
    return this.replied;
  }

  /** The waiting is over: the hook is told, and the page's own state shows again. */
  private endWaiting(): void {
    this.hooks.waiting(null);
  }
}
