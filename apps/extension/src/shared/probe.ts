/**
 * The site probe: whether a chat page still looks the way the site's adapter
 * expects, so a site that changed its layout is reported instead of causing a
 * silent pause. Counts and a verdict only; nothing a page says is ever kept
 * here, and nothing here reads a page (the adapter's `probe` does, and only
 * looks).
 */
import type { SiteMode } from '../providers/spec.ts';
import {
  PROBE_CHECK_NAMES,
  PROBE_COMPOSER_CHARS_MAX,
  PROBE_FOUND_MAX,
  PROBE_TRACE_MAX,
  PROBE_TRACE_TEXT_PATTERN,
  type ProbeCheck,
  type ProbeCheckName,
  type ProbeTraceEntry,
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
  /**
   * The last send of Galamay's ended as not sent while the page showed a new
   * user message that matched nothing (the adapter cannot read how the site
   * draws its messages). Cleared when a send is seen.
   */
  unconfirmedSend: boolean;
  /**
   * A message was taken as sent only by the tolerant match (its text on the
   * page differs from what was sent more than the normal rule allows): the
   * site has drifted. Page only, never on the wire; `probeOk` ignores it.
   */
  looseMatch: boolean;
  /**
   * The chat's tab is in the background: sites stop drawing in such a tab, so
   * a message not seen and a conversation not drawn say nothing about the
   * page (`probeOk`). Page only, never on the wire.
   */
  hidden: boolean;
  /**
   * Which mode of the site the page is in (Gemini: Chat or Task), from the
   * design the adapter picked, and on a start page from the site's own
   * switch; null for a site without modes. Page only, never on the wire:
   * `answerFrom` leaves it out.
   */
  mode: SiteMode | null;
}

/** What goes on the wire in `probe_result`, besides `re`, `tab` and `provider`. */
export interface ProbeAnswer {
  ok: boolean;
  checks: ProbeCheck[];
  busy: boolean;
  composerChars: number;
  /** Only when the probe asked for the trace (see `cleanTrace`). */
  trace?: ProbeTraceEntry[];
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
 *   chat does not count), a user message or an assistant message is found; and
 * - the last send of Galamay's was not left unconfirmed: a send that was not
 *   seen sent while the page showed a new user message that matched nothing
 *   (`unconfirmedSend`) means the site now draws its messages another way.
 *
 * The last two are not judged while the tab is in the background (`hidden`).
 */
export function probeOk(r: { checks: readonly ProbeCheck[]; composerChars: number; hasMessages: boolean; unconfirmedSend: boolean; hidden?: boolean }): boolean {
  // In a background tab a site may draw nothing: what it should have drawn is not looked for until the tab is shown.
  const hidden = r.hidden === true;
  if (r.unconfirmedSend && !hidden) return false;
  if (found(r.checks, 'composer') !== 1) return false;
  const buttons = found(r.checks, 'send_button') > 0 || found(r.checks, 'stop_button') > 0;
  if (!buttons && r.composerChars !== 0) return false;
  if (!hidden && r.hasMessages && found(r.checks, 'user_message') === 0 && found(r.checks, 'assistant_message') === 0) return false;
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
    ok: probeOk({ checks: r.checks, composerChars, hasMessages: r.hasMessages, unconfirmedSend: r.unconfirmedSend, hidden: r.hidden }),
    checks: r.checks.map((c) => ({ name: c.name, found: capCount(c.found, PROBE_FOUND_MAX) })),
    busy: r.busy,
    composerChars,
  };
}

/** The answer when nothing could be read: an unknown tab, a tab with no content script, or no answer in time. */
export function unreachableAnswer(): ProbeAnswer {
  return { ok: false, checks: [], busy: false, composerChars: 0 };
}

/** One trace entry as the wire takes it: a whole `at` and a text of the allowed characters, 1 to 160 of them. */
function traceEntryOk(e: unknown): e is ProbeTraceEntry {
  if (typeof e !== 'object' || e === null || Array.isArray(e)) return false;
  const at: unknown = Reflect.get(e, 'at');
  const text: unknown = Reflect.get(e, 'text');
  if (Object.keys(e).some((k) => k !== 'at' && k !== 'text')) return false;
  return typeof at === 'number' && Number.isSafeInteger(at) && at >= 0 && typeof text === 'string' && PROBE_TRACE_TEXT_PATTERN.test(text);
}

/**
 * A trace from a page, checked again here: an entry that is not one (wrong
 * type, another field, a text outside the allowed characters or length) is
 * dropped, and at most the newest `PROBE_TRACE_MAX` are kept. Anything that
 * is not a list is no trace.
 */
export function cleanTrace(x: unknown): ProbeTraceEntry[] {
  if (!Array.isArray(x)) return [];
  const out: ProbeTraceEntry[] = [];
  for (const e of x as unknown[]) if (traceEntryOk(e)) out.push({ at: e.at, text: e.text });
  return out.slice(-PROBE_TRACE_MAX);
}

/** Lists of entries as one list in time order (the order within a list is kept for entries at the same time), at most the newest `PROBE_TRACE_MAX`. */
export function mergeTrace(...lists: readonly (readonly ProbeTraceEntry[])[]): ProbeTraceEntry[] {
  const all = lists.flatMap((l) => l.map((e) => ({ at: e.at, text: e.text })));
  // Array.prototype.sort is stable.
  all.sort((a, b) => a.at - b.at);
  return all.slice(-PROBE_TRACE_MAX);
}
