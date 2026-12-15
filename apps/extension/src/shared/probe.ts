/**
 * The site probe: whether a chat page still looks the way the site's adapter
 * expects, so a site that changed its layout is reported instead of causing a
 * silent pause. Counts and a verdict only; nothing a page says is ever kept
 * here, and nothing here reads a page (the adapter's `probe` does, and only
 * looks).
 */
import {
  PROBE_CHECK_NAMES,
  PROBE_COMPOSER_CHARS_MAX,
  PROBE_FOUND_MAX,
  type ProbeCheck,
  type ProbeCheckName,
} from './protocol.ts';

/** How long the background waits for a page to answer a probe. */
export const PROBE_TIMEOUT_MS = 3000;

/** How long after it starts a page probes itself, once. */
export const PROBE_SELF_DELAY_MS = 3000;

/**
 * How many characters a message list must hold, white space runs counted as
 * one space, before the page counts as showing a conversation. A greeting or
 * a few suggestions on an empty chat is short; a conversation Galamay is
 * used in holds its instructions and is far longer.
 */
export const PROBE_MESSAGES_MIN_CHARS = 600;

/** The provider id sent when the tab is not known at all. */
export const UNKNOWN_PROVIDER = 'unknown';

/** A count as the wire carries it: a whole number from 0 to `max`. */
export function capCount(n: number, max: number): number {
  if (!Number.isFinite(n) || n < 0) return 0;
  return Math.min(Math.floor(n), max);
}

/** What one probe of a page found. `hasMessages` stays inside the page: it is never sent. */
export interface PageReading {
  checks: ProbeCheck[];
  busy: boolean;
  composerChars: number;
  /** The page's message list holds a conversation: some list's text, white space collapsed, is longer than `PROBE_MESSAGES_MIN_CHARS`. A short greeting does not count. */
  hasMessages: boolean;
}

/** What goes on the wire in `probe_result`, besides `re`, `tab` and `provider`. */
export interface ProbeAnswer {
  ok: boolean;
  checks: ProbeCheck[];
  busy: boolean;
  composerChars: number;
}

function found(checks: readonly ProbeCheck[], name: ProbeCheckName): number {
  return checks.find((c) => c.name === name)?.found ?? 0;
}

/**
 * The verdict, in one place so the rule is easy to change. The page looks
 * right when:
 * - the message box is found exactly once; and
 * - the send button or the stop button is found, or the message box is empty
 *   (many sites show the send button only while the box holds text); and
 * - when the page shows a conversation (a message list with more than
 *   `PROBE_MESSAGES_MIN_CHARS` characters of text; a short greeting on an empty
 *   chat does not count), a user message or an assistant message is found.
 */
export function probeOk(r: { checks: readonly ProbeCheck[]; composerChars: number; hasMessages: boolean }): boolean {
  if (found(r.checks, 'composer') !== 1) return false;
  const buttons = found(r.checks, 'send_button') > 0 || found(r.checks, 'stop_button') > 0;
  if (!buttons && r.composerChars !== 0) return false;
  if (r.hasMessages && found(r.checks, 'user_message') === 0 && found(r.checks, 'assistant_message') === 0) return false;
  return true;
}

/** The six checks in the fixed order, from counts by name; each count is capped (`chat_id` is 1 or 0 by its caller). */
export function orderedChecks(counts: Readonly<Record<ProbeCheckName, number>>): ProbeCheck[] {
  return PROBE_CHECK_NAMES.map((name) => ({ name, found: capCount(counts[name], PROBE_FOUND_MAX) }));
}

/** A reading turned into the answer: the verdict and the counts, capped as the wire says. */
export function answerFrom(r: PageReading): ProbeAnswer {
  const composerChars = capCount(r.composerChars, PROBE_COMPOSER_CHARS_MAX);
  return {
    ok: probeOk({ checks: r.checks, composerChars, hasMessages: r.hasMessages }),
    checks: r.checks.map((c) => ({ name: c.name, found: capCount(c.found, PROBE_FOUND_MAX) })),
    busy: r.busy,
    composerChars,
  };
}

/** The answer when nothing could be read: an unknown tab, a tab with no content script, or no answer in time. */
export function unreachableAnswer(): ProbeAnswer {
  return { ok: false, checks: [], busy: false, composerChars: 0 };
}
