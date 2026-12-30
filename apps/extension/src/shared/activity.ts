/**
 * What Galamay is doing for a chat right now, in one line: on the page's
 * status chip and in the side panel, while a task is active.
 *
 * Derived from the task's state, its cards, and whether Galamay is typing or
 * holding a message for that tab. Where the app sends its own activity
 * (`task_state.activity`) its words are used, and a running card's
 * `started_at` and `progress` come from the app too.
 */
import type { AdapterState, Card, EngineActivityKind, TaskActivity, TaskState } from './protocol.ts';
import { say, tr, trMark, type Key } from '../generated/i18n/tr.ts';
import { toolWords } from './tool-words.ts';

export const ACTIVITY_KINDS = ['approval', 'running', 'typing', 'ai', 'held', 'paused'] as const;
export type ActivityKind = (typeof ACTIVITY_KINDS)[number];

export interface Activity {
  kind: ActivityKind;
  /** The app's own words for it, in place of the extension's. */
  text?: string;
  /** `running`: the call's summary as its card shows it. */
  call?: string;
  /** `running`: how far the call is, as its server reports it ("Frame 3 of 10", "3 of 10"). */
  progress?: string;
  /** `running`: the call's tool, and how far it is as counts only ("3 of 10"): what the page may show. */
  tool?: string;
  count?: string;
  /** `running`: when the call started (ms since 1970); the seconds tick on the page and in the panel. */
  since?: number;
  /** `running`: when the call is stopped at the latest (its server's time limit); the time left ticks too. */
  endsAt?: number;
  /** `paused`: why, in the app's words. */
  reason?: string;
  /** `paused`: the app lets the task go on from the panel. */
  canContinue?: boolean;
  /** `paused`: Galamay's text is still in the message box and goes out with one press. */
  sendNow?: boolean;
  /**
   * `held`: Galamay waits to send its last message again because the site limits how fast messages come: when it
   * tries (ms since 1970), which try of how many. Numbers only, so the page may show it.
   */
  resend?: { at: number; attempt: number; of: number };
}

/** The app's activity kinds as the line knows them. */
const FROM_ENGINE: Record<EngineActivityKind, ActivityKind | null> = {
  planning: 'ai',
  waiting_approval: 'approval',
  running: 'running',
  typing_results: 'typing',
  waiting_for_chat: 'held',
  waiting_for_ai: 'ai',
  paused: 'paused',
  ended: null,
};

export interface ActivityInput {
  state: TaskState | null;
  reason: string | null;
  cards: readonly Pick<Card, 'id' | 'tool' | 'summary' | 'status' | 'started_at' | 'ends_at' | 'progress'>[];
  /** When each card was first seen running (card id -> ms since 1970). */
  runningSince: ReadonlyMap<string, number>;
  /** Galamay is typing a message into this chat now. */
  typing: boolean;
  /** Galamay holds a message until the chat is free (the AI replying, or text in the message box). */
  held: boolean;
  /** The app's own activity for the task (`task_state.activity`), when it sends one. */
  engine?: TaskActivity | undefined;
  /** The page waits to send Galamay's last message again after a short speed limit of the site. */
  resend?: { at: number; attempt: number; of: number } | undefined;
}

/**
 * The site needs the user: the adapter's states where nothing goes on until
 * they act on the chat page, with the words that say why. One table, for the
 * page's chip (its second part) and the side panel's line for the chat.
 */
export const NEEDS_YOU_WORDS = {
  captcha: trMark('The site is checking that you are a person'),
  needs_user: trMark('The site is asking something'),
  message_cap: trMark("The site's message limit is reached"),
  signed_out: trMark('Signed out of the site'),
} as const satisfies Partial<Record<AdapterState, string>>;

/** The words for an adapter state where the site needs the user; null for any other state. In English: `trKey` them where they are drawn. */
export function needsYouWords(state: AdapterState | null): Key | null {
  return state !== null && Object.hasOwn(NEEDS_YOU_WORDS, state) ? NEEDS_YOU_WORDS[state as keyof typeof NEEDS_YOU_WORDS] : null;
}

/**
 * The line with the chip's `file waiting`: why nothing is typed, and what ends
 * it. One line of the chip holds about 60 characters; the side panel says what
 * to press when the file was removed.
 */
export const FILE_WAITING_WORDS = trMark('Galamay types nothing until you send the attached file');

/** The line with the chip's `not connected` once the extension was reloaded, updated or removed under the open page. */
export const RELOAD_WORDS = trMark('Reload this page to use Galamay here');

/** The line with the chip's `not connected` while the app is away: the one thing to do. */
export const OPEN_APP_WORDS = trMark('Open the Galamay app.');
/** The same line where that is not the thing to do: the browser is not paired, or the app's version does not fit. A click on the chip opens the panel, which says more. */
export const PAIR_WORDS = trMark('Pair with the Galamay app.');
export const UPDATE_WORDS = trMark('Galamay needs an update.');

/** What a click on the chip says where the browser lets no page open the side panel (Firefox). */
export const CLICK_ICON_WORDS = trMark('Click the Galamay icon');

/** The pause the extension can help with: its text was typed but never went out. */
const NOT_SENT = /\(not_sent\)/;
export const NOT_SENT_WORDS = trMark('Galamay typed the results but could not send them. They are still in the message box.');

/** What Galamay is doing for a task now; null when the task is not active. */
export function deriveActivity(i: ActivityInput): Activity | null {
  const e = i.engine;
  if (i.state === 'paused') {
    const reason = i.reason ?? '';
    const notSent = NOT_SENT.test(reason);
    return {
      kind: 'paused',
      reason: notSent ? NOT_SENT_WORDS : reason,
      // An app that says what a task does also takes `resume` for a paused one.
      ...(e !== undefined ? { canContinue: true } : {}),
      ...(e !== undefined && !notSent && e.text !== '' ? { text: e.text } : {}),
      ...(notSent ? { sendNow: true } : {}),
    };
  }
  if (i.state !== 'running' && i.state !== 'waiting_approval') return null;
  // The site refused the last message for a speed limit: the wait before it is typed again is what Galamay is doing.
  if (i.resend !== undefined && i.state === 'running') return { kind: 'held', resend: i.resend };
  const running = i.cards.find((c) => c.status === 'running');
  const call = running === undefined ? {} : runningOf(running, i.runningSince);
  if (e !== undefined) {
    const kind = FROM_ENGINE[e.kind];
    if (kind !== null && kind !== 'paused') {
      // Galamay's own holding of a message is known here first.
      if (i.held && kind !== 'approval') return { kind: 'held' };
      return { kind, ...(e.text !== '' ? { text: e.text } : {}), ...(kind === 'running' ? call : {}) };
    }
  }
  if (i.state === 'waiting_approval' || i.cards.some((c) => c.status === 'needs_approval')) return { kind: 'approval' };
  if (i.held) return { kind: 'held' };
  if (i.typing) return { kind: 'typing' };
  if (running) return { kind: 'running', ...call };
  return { kind: 'ai' };
}

function runningOf(c: Pick<Card, 'id' | 'tool' | 'summary' | 'started_at' | 'ends_at' | 'progress'>, seen: ReadonlyMap<string, number>): Partial<Activity> {
  const since = c.started_at ?? seen.get(c.id);
  const p = c.progress;
  // Not marked: a pattern this short would fit other sentences. `progressWords` translates it from its parts.
  const count = p?.total !== undefined ? `${String(p.done)} of ${String(p.total)}` : undefined;
  const progress = p?.message !== undefined && p.message !== '' ? p.message : count;
  return {
    call: c.summary,
    tool: c.tool,
    ...(since !== undefined ? { since } : {}),
    ...(c.ends_at !== undefined ? { endsAt: c.ends_at } : {}),
    ...(progress !== undefined ? { progress } : {}),
    ...(count !== undefined ? { count } : {}),
  };
}

/**
 * The activity as the page's chip may show it: nothing from the user's
 * computer reaches the page (a call's summary, the app's words, a server's
 * progress message and a pause reason can all name local paths). The tool's
 * name, counts and the extension's own fixed words stay; the side panel
 * shows the rest.
 */
export function pageActivity(a: Activity | null): Activity | null {
  if (a === null) return null;
  switch (a.kind) {
    case 'running':
      return {
        kind: 'running',
        ...(a.tool !== undefined ? { call: a.tool } : {}),
        ...(a.count !== undefined ? { progress: a.count } : {}),
        ...(a.since !== undefined ? { since: a.since } : {}),
        ...(a.endsAt !== undefined ? { endsAt: a.endsAt } : {}),
      };
    case 'paused':
      return { kind: 'paused', reason: a.sendNow === true ? NOT_SENT_WORDS : PAUSED_PAGE_WORDS };
    case 'held':
      return { kind: 'held', ...(a.resend !== undefined ? { resend: a.resend } : {}) };
    default:
      return { kind: a.kind };
  }
}

/** A pause on the page: its reason may name local paths, so it is read in the side panel. */
export const PAUSED_PAGE_WORDS = trMark('the Galamay side panel says why.');

/** Seconds as the line shows them: "42 s", "3 min 5 s". */
export function elapsedText(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return tr('{s} s', { s: String(s) });
  const m = Math.floor(s / 60);
  return tr('{m} min {s} s', { m: String(m), s: String(s % 60) });
}

/**
 * The line of a running call: the app's words, else the call, else the word
 * alone. `bare`: the state is already said beside it, so the call stands alone.
 */
function runningWords(a: Activity, bare: boolean): string {
  if (a.text !== undefined) return say(a.text).replace(/\.$/, '');
  if (a.call === undefined || a.call === '') return tr('Running');
  // With `tool` set, `call` is the app's summary; without it (the page's form) it is a tool's name, said in words.
  const words = a.tool === undefined ? toolWords(a.call) : null;
  if (words !== null) return words;
  const call = (a.tool !== undefined ? say(a.call) : a.call).replace(/\.$/, '');
  return bare ? call : tr('Running: {call}', { call });
}

/** How far a running call is: the extension's counts, or a server's own message, which stays as it is. */
function progressWords(a: Activity, progress: string): string {
  if (a.tool !== undefined && progress !== a.count) return progress;
  return progress.replace(/^(\d+) of (\d+)$/, (_, done: string, total: string) => tr('{done} of {total}', { done, total }));
}

/**
 * The activity in words, in the user's language (drawn only, never sent);
 * `now` for the running call's seconds. `bare`: for the panel's task head,
 * where the state is said already ("Running", "Paused").
 */
export function activityText(a: Activity, now: number, bare = false): string {
  if (a.resend !== undefined && a.kind === 'held') return resendText(a.resend, now);
  if (a.text !== undefined && a.kind !== 'running' && a.kind !== 'paused') return say(a.text);
  switch (a.kind) {
    case 'approval':
      return tr('Waiting for your answer');
    case 'running': {
      const parts = [
        runningWords(a, bare),
        ...(a.progress !== undefined ? [progressWords(a, a.progress)] : []),
        ...(a.since !== undefined ? [elapsedText(now - a.since)] : []),
        ...(a.endsAt !== undefined && a.endsAt > now ? [tr('{time} left', { time: elapsedText(a.endsAt - now) })] : []),
      ];
      return parts.join(', ');
    }
    case 'typing':
      return tr('Typing the results');
    case 'ai':
      return tr('Waiting for the AI');
    case 'held':
      return tr('Waiting for the chat to be free');
    case 'paused': {
      const why = say(a.text ?? a.reason ?? '');
      if (why === '') return tr('Paused');
      return bare ? why : tr('Paused: {why}', { why });
    }
  }
}

/** The wait before Galamay sends its last message again after a speed limit of the site, with the time left. */
function resendText(r: NonNullable<Activity['resend']>, now: number): string {
  return tr('Waiting to send the results again, in {time}: the site limits how fast messages come (try {attempt} of {of})', {
    time: elapsedText(Math.max(0, r.at - now)),
    attempt: String(r.attempt),
    of: String(r.of),
  });
}

/** Whether the line ticks (shows seconds). */
export function ticks(a: Activity | null): boolean {
  if (a?.kind === 'held') return a.resend !== undefined;
  return a?.kind === 'running' && (a.since !== undefined || a.endsAt !== undefined);
}

const CALL_CHARS = 200;
const REASON_CHARS = 500;

/** An activity from another part of the extension, checked; null for anything else. */
export function readActivity(x: unknown): Activity | null {
  if (typeof x !== 'object' || x === null) return null;
  const o = x as Record<string, unknown>;
  const kind = o['kind'];
  if (typeof kind !== 'string' || !(ACTIVITY_KINDS as readonly string[]).includes(kind)) return null;
  const out: Activity = { kind: kind as ActivityKind };
  const text = o['text'];
  if (typeof text === 'string' && text.length <= REASON_CHARS) out.text = text;
  const call = o['call'];
  if (typeof call === 'string' && call.length <= CALL_CHARS) out.call = call;
  const progress = o['progress'];
  if (typeof progress === 'string' && progress.length <= CALL_CHARS) out.progress = progress;
  for (const k of ['tool', 'count'] as const) {
    const v = o[k];
    if (typeof v === 'string' && v.length <= CALL_CHARS) out[k] = v;
  }
  const since = o['since'];
  if (typeof since === 'number' && Number.isFinite(since)) out.since = since;
  const endsAt = o['endsAt'];
  if (typeof endsAt === 'number' && Number.isFinite(endsAt)) out.endsAt = endsAt;
  const reason = o['reason'];
  if (typeof reason === 'string' && reason.length <= REASON_CHARS) out.reason = reason;
  const resend = o['resend'];
  if (typeof resend === 'object' && resend !== null && kind === 'held') {
    const r = resend as Record<string, unknown>;
    const at = r['at'];
    const attempt = r['attempt'];
    const of = r['of'];
    if (typeof at === 'number' && Number.isFinite(at) && at >= 0 && typeof attempt === 'number' && Number.isSafeInteger(attempt) && attempt >= 0 && typeof of === 'number' && Number.isSafeInteger(of) && of >= 1 && of <= 10) {
      out.resend = { at, attempt, of };
    }
  }
  if (o['canContinue'] === true) out.canContinue = true;
  if (o['sendNow'] === true) out.sendNow = true;
  return out;
}
