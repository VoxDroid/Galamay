/**
 * Messages between the extension's own parts (content script, background
 * service worker, side panel and pairing page). They travel over
 * `chrome.runtime` ports, never over `window.postMessage` or DOM events, so
 * page scripts cannot see or send them. The receiving side still validates
 * every message, because a content script runs next to a hostile page.
 */
import {
  ADAPTER_STATES,
  APPROVAL_MODES,
  ATTACHMENTS_MAX,
  ATTACHMENT_BYTES_MAX,
  ATTACHMENT_MIME_CHARS,
  ATTACHMENT_NAME_CHARS,
  CHAT_MODEL_CHARS,
  PROBE_CHECK_NAMES,
  PROBE_COMPOSER_CHARS_MAX,
  PROBE_FOUND_MAX,
  REMEMBER,
  REPLY_MAX_CHARS,
  SITE_MODES,
  type SiteMode,
  type AdapterState,
  type ApprovalMode,
  type CallPreview,
  type Card,
  type DecidedCall,
  type PathStyle,
  type ProbeCheck,
  type ProbeTraceEntry,
  type ChatLimits,
  type TodoItem,
  PROCESS_ID_CHARS,
  type ProcessEntry,
  type Remember,
  type TaskState,
  type TaskActivity,
  type UndoFailure,
  PROMPT_CHARS,
  PROMPT_NAME_CHARS,
  PROMPTS_MAX,
  type SavedPrompt,
} from './protocol.ts';
import { trMark } from '../generated/i18n/tr.ts';
import type { UpdateNote } from '../background/app-copy.ts';
import type { Catalog } from '../generated/i18n/tr.ts';
import { isB64Value } from './auth.ts';
import { PAGES_FILE_CHARS_MAX } from './attach-page.ts';
import { readActivity, type Activity } from './activity.ts';
import { cleanTrace } from './probe.ts';
import { isAttachFailure } from '../background/attachments.ts';
import type { LinkStatus, PairResult } from '../background/link.ts';

/** The end of the `version_name` the app gives the manifest of its copy of the extension. */
export const FROM_APP = ' (from the Galamay app)';

export const CONTENT_PORT = 'galamay-content';
export const PANEL_PORT = 'galamay-panel';

/** Every text the extension types into a chat starts with this (protocol section 5). */
export const GALAMAY_MARKER = '[galamay';
export const INSTRUCTIONS_START = '[galamay instructions]';
export const INSTRUCTIONS_END = '[/galamay instructions]';
export const RESULTS_START = '[galamay results]';
export const RESULTS_END = '[/galamay results]';

/**
 * The only words the in-page status chip can show. Nothing else ever reaches
 * the page. `done` and `failed`: how the tab's last task ended, until the
 * next message. `not sent`: a message the user sent was held back because
 * Galamay's instructions could not be added to it (shown for a short while).
 * `off`: Galamay is switched off in the browser (or on this site) and leaves
 * the page alone. `not in use`: Galamay works only in the chats the user
 * picks, and this chat is not one of them, so it leaves the page alone.
 * `not connected`: the Galamay app has been away for a few seconds, so a
 * message goes out without Galamay (it takes the place of idle only).
 * `needs you`: the site itself waits for the user (a bot check, a question,
 * a message limit, a sign-in); the page puts it up by itself from the
 * adapter's state, and the background never sends it. `file waiting`: a page
 * file the user attached may be in the message box, so Galamay types nothing;
 * the page puts it up by itself too.
 */
export const CHIP_WORDS = ['idle', 'working', 'needs approval', 'paused', 'not sent', 'off', 'not in use', 'not connected', 'needs you', 'file waiting', 'done', 'failed'] as const;
export type ChipWord = (typeof CHIP_WORDS)[number];

/** Why the chip says `not connected` when opening the app would not help: the browser is not paired with it, or one of the two needs an update. */
export const CHIP_NEEDS = ['pair', 'update'] as const;
export type ChipNeed = (typeof CHIP_NEEDS)[number];

/** How far the AI's to-do list is, as the chip may show it: counts only, never the items' words. */
export interface TodoCount {
  done: number;
  total: number;
}

export function todoCount(items: readonly TodoItem[] | undefined): TodoCount | null {
  if (items === undefined || items.length === 0) return null;
  return { done: items.filter((i) => i.status === 'done').length, total: items.length };
}

/** What the page sends by `runtime.sendMessage` (it must carry the user's click) to open the side panel for its tab. */
export const OPEN_PANEL = 'galamay-open-panel';

/**
 * Send failures where the text was certainly not sent. `not_recorded`: the
 * record that keeps a send from being typed twice could not be stored, so
 * nothing was typed. `not_inserted`: the composer did not take the text as
 * text and was emptied again. (`pasted_as_attachment` is final: the site
 * made the text an attachment, which was removed; typing it again would do
 * the same.) The engine's single
 * retry of the same `(task, seq)` may type these. Every other result
 * (success, `not_sent`, `page_left_during_send` and anything unknown) is
 * final: a repeat gets the same answer and nothing is typed.
 */
export function notTyped(error: string | undefined): boolean {
  if (error === undefined) return false;
  return (
    error === SWITCHED_OFF ||
    error === NOT_IN_USE ||
    error.startsWith('provider_') ||
    error === 'adapter_stopped' ||
    error === 'composer_not_found' ||
    error === 'composer_not_empty' ||
    error === 'composer_changed' ||
    error === 'send_button_unavailable' ||
    error === 'tab_not_available' ||
    error === 'not_recorded' ||
    error === 'not_inserted' ||
    // Not typed: the chat was busy; the app sends it again (protocol section 9, "Delivery").
    error === 'chat_busy' ||
    error === PAGE_FILE_HELD ||
    isAttachFailure(error)
  );
}

/**
 * The answer to a message from the app while a page file the user attached
 * may be in the message box: nothing was typed. The app shows these words
 * as they are, so they say what ends the wait.
 */
export const PAGE_FILE_HELD = 'a file you attached is still in the message box; send your message, or press The file is gone';

/**
 * The `delivery` error for a text the app asked to type while Galamay is
 * switched off for that tab: nothing was typed. The engine sends it once
 * more and then pauses the task, quoting these words (protocol section 9,
 * "Delivery"); the user lets the task go on by switching Galamay on and
 * sending a message in the chat.
 */
export const SWITCHED_OFF = 'Galamay is switched off in the browser';

/**
 * The `delivery` error for a text the app asked to type into a chat
 * Galamay is not used in ("Only when I ask", and the user has not chosen
 * this chat, or stopped using Galamay in it): nothing was typed. As with
 * `SWITCHED_OFF`, the engine sends it once more and then pauses the task,
 * quoting these words.
 */
export const NOT_IN_USE = 'Galamay is not in use in this chat';

/** What the page answers a request to press the site's mode switch (`set_mode`): the adapter's `SetModeResult`, and `not_ready` for a chat that is not idle. */
export const PAGE_MODE_RESULTS = ['ok', 'already', 'off', 'not_available', 'not_start_page', 'not_ready'] as const;
export type PageModeResult = (typeof PAGE_MODE_RESULTS)[number];

/**
 * The words for a switch that was not made, as the engine sends them to the
 * agent (`page_mode_result.error`): plain, and none of them quotes the page.
 */
export const PAGE_MODE_WORDS: Record<Exclude<PageModeResult, 'ok' | 'already'>, string> = {
  off: 'Galamay is switched off for this site, or not in use in this chat. The user can turn it on in the side panel.',
  not_available: 'The page has no mode switch to press now, or pressing it did not change the mode.',
  not_start_page: 'This chat already has messages, and the user has not allowed switching in such a chat.',
  not_ready: 'The chat is not idle: the AI is writing, or the message box is in use.',
};

/** Longest provider id taken from the side panel. */
const MAX_PROVIDER = 64;

/** Most chats chosen for Galamay ("Only when I ask") kept in a browser session, all sites together. */
export const MAX_CHOSEN = 500;

/** Longest key for one `(task, seq)` send. */
const MAX_KEY = 600;

const MAX_TEXT = 1024 * 1024;

// ---- content script -> background ------------------------------------------

/**
 * What keeps Galamay from working on a page of a supported site, named for
 * the side panel: not one of the site's chat pages, a design of the site
 * Galamay does not support, or a part it works with that is not found.
 */
export const PAGE_PROBLEMS = ['off_route', 'design', 'composer', 'messages'] as const;
export type PageProblem = (typeof PAGE_PROBLEMS)[number];

/**
 * What the user should know about a page that Galamay still works on, named
 * for the side panel. `web_search`: the site's own web search is switched on
 * for the next message (ProviderSpec.webSearchOn), so the AI may mix web
 * content into its reply. Galamay never changes such a setting itself.
 * `background`: the chat's tab is not the one in front and something waits
 * for the site to draw; sites stop drawing in such a tab. The adapter then
 * does not judge the page by what it draws (a reply that stops, a message
 * not seen sent, a part not found). Page and side panel only: no wire message
 * carries it.
 * `site_asks`: the site shows its own permission card and waits for the
 * user's answer (`states.needsUserAsks`). Galamay never answers it.
 */
export const PAGE_NOTES = ['web_search', 'background', 'site_asks'] as const;
export type PageNote = (typeof PAGE_NOTES)[number];

/**
 * Which conversation a message is about. `chatId` is the provider's own id
 * read from the page address (null when it has none); `session` is a random
 * token the content script makes for each page load and each new chat.
 * Neither goes on the wire as is: the background derives `chat` from them.
 */
export interface Conv {
  chatId: string | null;
  session: string;
}

/**
 * A finished reply. `text` is null when the reply is longer than the limit
 * of protocol section 3 ("Reply size"): such a reply is never read further
 * or sent on, only its length `chars` (UTF-16 code units) is.
 */
export interface ReplyReport {
  turn: number;
  text: string | null;
  chars: number;
  complete: boolean;
  /** The reply replaces one already reported for this turn (regenerated, or the message that asked was edited). */
  again?: boolean;
}

export type ContentToBg =
  /** `lost`: messages this page could not keep for the worker since its last hello. */
  | ({ k: 'hello'; state: AdapterState; inflight: string[]; lost: number; problems: PageProblem[]; notes: PageNote[] } & Conv)
  | ({ k: 'state'; state: AdapterState; problems: PageProblem[]; notes: PageNote[] } & Conv)
  /** `own`: typed for a message the app sent by itself, so not the user's act. */
  | ({ k: 'user_message'; text: string; turn: number; own?: true } & Conv)
  | ({ k: 'expect'; turn: number } & Conv)
  | ({ k: 'assistant_done' } & ReplyReport & Conv)
  /** The reply for `turn` finished with a code block that could not be read whole: it is not passed on, and the side panel says so. */
  | ({ k: 'reply_unread'; turn: number } & Conv)
  | { k: 'delivery'; rid: string; key: string; ok: boolean; error?: string }
  | { k: 'instructions_delivered'; chatId: string; hash: string }
  /** The block will go in front of the next message in this chat again (the user asked in the side panel): forget that it went there. */
  | { k: 'instructions_again'; chatId: string }
  /** The user pressed Stop on the chip: stops the live task of this tab, and nothing else. */
  | { k: 'stop' }
  /** A saved prompt asked for in the side panel could not be put into the message box. */
  | { k: 'insert_failed' }
  /** The conversation's title as the page shows it now (debounced); empty means none. */
  | { k: 'title'; title: string }
  /** What an `attach` came to: null when the file is in the message box, else why not. */
  | { k: 'attach_result'; rid: string; error: string | null }
  /** Whether a page file the user attached may still be in the message box of the chat shown: Galamay sends nothing of its own meanwhile. */
  | { k: 'page_file'; waiting: boolean }
  /** Whether the tab is in the background, the site's mode (null: the site has none) and the chosen model's name (null: none read); sent when one changes. */
  | { k: 'page'; hidden: boolean; mode: SiteMode | null; model: string | null }
  /** The outcome of a `set_mode` (see `BgToContent`), with the mode the page shows after it. */
  | { k: 'mode_result'; rid: string; result: PageModeResult; mode: SiteMode | null }
  /** A send of Galamay's waits until the chat is free (the AI replying, or text in the message box): `on`, or typing it now. */
  | { k: 'held'; key: string; on: boolean }
  /** The send `key` was pressed in a background tab and waits for the tab to be shown. */
  | { k: 'parked'; key: string; on: boolean }
  /**
   * The page waits to type Galamay's last message again after a short speed limit of the site (`states.messageCapText.retry`):
   * `at` is when (ms since 1970) it tries, `attempt` is which try of `of` this is; `at: null` means it waits no more.
   */
  | { k: 'resend'; at: number | null; attempt: number; of: number }
  /**
   * The user's own message could not get the instruction block in front of
   * it as text (`not_inserted`), or the site made it an attachment
   * (`pasted_as_attachment`). Their text was put back; nothing was sent.
   */
  | { k: 'send_blocked'; reason: SendBlocked }
  /**
   * Whether Galamay is used in the conversation the page shows now (see
   * `Mode`). Sent when that changes; `chatId` is the conversation's id, null
   * for one without an id yet. `remember`: the user chose (or stopped using)
   * this conversation, or a chat chosen before it had an id just got one, so
   * the background keeps (or drops) the id for the browser session.
   */
  | { k: 'in_use'; on: boolean; chatId: string | null; remember: boolean }
  /**
   * What a probe of the page found (see src/shared/probe.ts): counts and a
   * verdict, never page text. `rid` names the background's `probe` it
   * answers; null for a probe the page ran by itself. `trace`: the page's
   * trace (src/content/trace.ts), only when the probe asked for it.
   */
  | { k: 'probe_result'; rid: string | null; ok: boolean; checks: ProbeCheck[]; busy: boolean; composerChars: number; trace?: ProbeTraceEntry[] }
  /** The outcome of a `say` (see `BgToContent`): sent as the user's message, or why not. */
  | { k: 'say_result'; rid: string; ok: boolean; error?: string };

export const SEND_BLOCKED = ['not_inserted', 'pasted_as_attachment'] as const;
export type SendBlocked = (typeof SEND_BLOCKED)[number];

// ---- background -> content script ------------------------------------------

export interface ContentInit {
  k: 'init';
  instructions: string | null;
  /** chat id -> hash of the instruction block already put into that chat. */
  delivered: Record<string, string>;
  /** The reply the engine still waits for: conversation key (see `chatKey`) and turn. */
  expect: { key: string; turn: number } | null;
  /** Conversation key -> last assistant turn reported to the engine. */
  reported: Record<string, number>;
  /** Conversation key -> highest turn used in it, kept across browser restarts: a new turn is always above it. */
  turns: Record<string, number>;
  /** How Galamay works on this page: the user's mode, or `off` when it is switched off for the site. */
  mode: Mode;
  /** Ids of this site's chats the user chose for Galamay in this browser session (mode `ask`). */
  chosen: string[];
  /** Whether Galamay's own text in the chat is collapsed into a chip. */
  collapse: boolean;
  /** Whether Galamay presses Skip on a site's "which reply is better" question (the spec's `skipCard`). */
  skipCard: boolean;
}

export type BgToContent =
  | ContentInit
  | { k: 'instructions'; text: string }
  /** Highest turns used in conversations, for one the page just opened. */
  | { k: 'turns'; turns: Record<string, number> }
  /**
   * `files`: how many `file` messages for this `key` came just before; they go into the composer first.
   * `session`: the conversation the text is for (`Conv.session`); the page types it into no other.
   */
  | { k: 'send_text'; rid: string; key: string; text: string; files?: number; task?: string; session?: string }
  /** One checked file of the send `key` (`index` from 0), as standard base64; sent one by one to keep each message small. */
  | { k: 'file'; key: string; index: number; name: string; mime: string; b64: string }
  /** The user's "Attach a page": put this text file into the message box. Nothing is typed or sent. */
  | { k: 'attach'; rid: string; name: string; text: string }
  /** The user says the attached page file is no longer in the message box. */
  | { k: 'file_gone' }
  | { k: 'stop_reply' }
  /** `count`: how far the task's to-do list is, when there is one. `need`: what `not connected` asks of the user, when that is not to open the app. */
  | { k: 'chip'; word: ChipWord; count?: TodoCount; need?: ChipNeed }
  /** The mode changed for this page (see `ContentInit.mode`). */
  | { k: 'mode'; mode: Mode }
  /** The user pressed "Use Galamay in this chat" (`on`) or "Stop using Galamay in this chat" in the side panel. */
  | { k: 'use'; on: boolean }
  /** The ids of this site's chosen chats changed (a chat was chosen or let go in another tab). */
  | { k: 'chosen'; ids: string[] }
  /** Collapsing Galamay's own text in the chat was turned on or off. */
  | { k: 'collapse'; on: boolean }
  /** Pressing Skip on a site's "which reply is better" question was turned on or off. */
  | { k: 'skip_card'; on: boolean }
  /** Put Galamay's instructions in front of the next message in the chat shown once more (the user asked in the side panel). */
  | { k: 'again' }
  /** The language of the chip, with the texts it needs; none for English. */
  | { k: 'language'; code: string; texts: Catalog }
  /** The user's saved prompts, for `/name` at the start of their message. */
  | { k: 'prompts'; list: SavedPrompt[] }
  /** Put this prompt into the message box, around what the user has typed there. Nothing is sent. */
  | { k: 'insert'; prompt: SavedPrompt }
  /** What Galamay is doing for this chat now, for the chip's live line; null: nothing. */
  | { k: 'activity'; a: Activity | null }
  /** "Send now" in the side panel: Galamay's text typed but not sent goes out with the send button. */
  | { k: 'send_typed' }
  /** Look at the page and answer with `probe_result` and the same `rid`; with `trace`, the page's trace too. Reads only: nothing on the page changes. */
  | { k: 'probe'; rid: string; trace?: true }
  /** Type `text` into the message box and send it as the user's own message (the app's `say`); answered with `say_result`. */
  | { k: 'say'; rid: string; text: string; conv?: Conv; now?: true }
  /** Press the site's own mode switch (the app's `set_page_mode`); answered with `mode_result`. `anyChat`: also in a chat that holds messages. */
  | { k: 'set_mode'; rid: string; mode: SiteMode; anyChat: boolean };

// ---- side panel and pairing page -> background ------------------------------

export type PanelToBg =
  | { k: 'subscribe' }
  /** `calls` carry the `preview` of each call preview the panel showed. */
  | { k: 'decision'; task: string; calls: DecidedCall[]; allow: boolean; remember: Remember }
  | { k: 'stop'; task: string }
  /** Stops one program the AI started in the chat of `tab`. */
  | { k: 'stop_process'; tab: number; process: string }
  | { k: 'undo'; task: string }
  | { k: 'pair'; code: string; req: number }
  | { k: 'unpair' }
  | { k: 'reconnect' }
  /** The user closed the note about a newer extension. */
  | { k: 'update_note_seen' }
  | { k: 'dismiss'; id: number }
  /** Sets how Galamay works in this browser: in every chat, only in the chats the user picks, or not at all. */
  | { k: 'mode'; mode: Mode }
  /** Switches Galamay on or off on one site (`provider`); off wins over the mode. */
  | { k: 'switch'; on: boolean; provider: string }
  /** Uses Galamay in the chat of `tab` from now on (`on`), or stops using it there (mode `ask`). */
  | { k: 'use'; tab: number; on: boolean }
  /** Turns collapsing Galamay's own text in the chat on or off. */
  | { k: 'collapse'; on: boolean }
  /** Turns pressing Skip on a site's "which reply is better" question on or off. */
  | { k: 'skip_card'; on: boolean }
  /** Sets the shortest time between Galamay's messages on one site (`provider`), 0 to 60,000 ms. */
  | { k: 'pacing'; provider: string; ms: number }
  /** Lowers the app's approval mode (only toward manual; the background refuses anything else). */
  | { k: 'set_mode'; mode: ApprovalMode }
  /** Sends Galamay's instructions again in front of the next message in the chat of `tab`. */
  | { k: 'again'; tab: number }
  /** Put the saved prompt `name` into the chat's message box. */
  | { k: 'insert'; tab: number; name: string }
  /** "Send now": the results Galamay typed but could not send in this tab go out. */
  | { k: 'send_now'; tab: number }
  /** "Continue" for a paused task, where the app allows it. */
  | { k: 'continue'; task: string }
  /** "Stop" on a running call of a server the user connected. */
  | { k: 'stop_call'; task: string; callId: string }
  /** "Check again": probes the page of `tab` here, without asking the app. */
  | { k: 'probe'; tab: number }
  /** This panel has asked for permissions under the entry `id` (src/shared/page-access.ts), or has ended it. Posted before the question. */
  | { k: 'page_access'; id: string; open: boolean }
  /** "The file is gone", pressed by the user: Galamay may send into the chat of `tab` again. */
  | { k: 'file_gone'; tab: number }
  /** "Attach a page", from the user's click only: the pages read, as one text file for the chat of `tab`. */
  | { k: 'attach_page'; req: number; tab: number; name: string; text: string };

// ---- background -> side panel ------------------------------------------------

export interface ApprovalView {
  /** The calls the app offers: the newest `approval` of the task is the whole offer (section 9, "Approval"). */
  calls: CallPreview[];
  /**
   * call_id -> the answer this panel sent and the app has not settled yet.
   * Never what happened: the app's cards and its next `approval` or
   * `task_state` say that. Taken back when the app refuses the answer.
   */
  sent: Record<string, SentAnswer>;
  /** When the request comes in several messages: how many there are, and which have arrived. */
  parts?: { of: number; got: number[] };
  /**
   * The link session it came in (see `TaskView.session`). Only a request of
   * the current session can be answered; one from before the app reconnected
   * waits until the app sends it again.
   */
  session?: string | null;
}

export type SentAnswer = 'allow' | 'deny';

/**
 * The start of `s`, at most `max` UTF-16 code units long, never ending in
 * the first half of a surrogate pair: when the limit falls inside a pair,
 * the cut is one unit earlier.
 */
export function cutUnits(s: string, max: number): string {
  if (s.length <= max) return s;
  const last = s.charCodeAt(max - 1);
  return s.slice(0, last >= 0xd800 && last <= 0xdbff ? max - 1 : max);
}

/** True while some messages of a request sent in parts have not arrived. */
export function partsMissing(a: ApprovalView): number {
  return a.parts ? a.parts.of - a.parts.got.length : 0;
}

export interface TaskView {
  task: string;
  tab: number;
  /** The conversation (wire `chat`) its tab showed when the app first spoke of it. */
  chat?: string;
  state: TaskState | null;
  reason: string | null;
  /** The app's own words for what the task does now (`task_state.activity`), when it sends them. */
  activity?: TaskActivity;
  cards: Card[];
  approval: ApprovalView | null;
  /** The AI's to-do list for this task, as the app last sent it. */
  todo?: TodoItem[];
  /** When the app said the task ended. */
  endedAt?: number;
  undo: { pending: boolean; restored?: number; failed?: UndoFailure[]; moreFailed?: number } | null;
  /**
   * The app's answer to something the user asked of this task (a decision,
   * stop or undo) when it was not done, in plain words. It belongs to that
   * moment: the app's next `approval` or `task_state` for the task, the
   * user's next request for it, and a new session take it away (one
   * exception: "the request changed" stays next to the new request it
   * explains until the user answers it or the request closes).
   */
  error: string | null;
  /**
   * Paths the app named in this task's requests, newest first: the text the
   * app writes for the task shows exactly these with the system's separators.
   */
  paths?: string[];
  /** The app's error code for `error`, when it came from the app (for example `preview_mismatch`). */
  errorCode?: string | null;
  /**
   * An earlier task of a tab goes to the panels without its steps, its
   * request and its paths: only how many of its changes can be undone.
   */
  undoable?: number;
  updatedAt: number;
  /**
   * When Galamay first heard of the task. A tab's tasks are ordered by it: an
   * earlier task the app reports on (an undo, a late step) stays earlier.
   * Records stored before it existed use `updatedAt`.
   */
  startedAt?: number;
  /**
   * The link session in which the app last told anything about this task. A
   * session starts with each `welcome`; after a new one, what the panel shows
   * for an open task (its state, a request) is not trusted until the app
   * speaks of the task again in that session.
   */
  session?: string | null;
  /**
   * The app did not confirm this open task after it reconnected: it no
   * longer knows it (it restarted without it, or it is another app).
   */
  gone?: boolean;
  /**
   * A request the panel showed was withdrawn after the app reconnected: the
   * app reports the task no longer waiting (`ended`), named the task but did
   * not send the request again (`closed`), or no longer has the task (`unknown`).
   */
  withdrawn?: Withdrawn | null;
  /** Steps dropped from the start of the list to keep it bounded; the app's History has them all. */
  earlier?: number;
  /** The highest step number among the dropped steps: a late update to one of them is not shown again. */
  earlierStep?: number;
}

export type Withdrawn = 'ended' | 'closed' | 'unknown';

/** Section 3, "After welcome": what the user is told of a task the app did not name. */
export const GONE_WORDS = trMark('Galamay no longer has this task (it was closed or restarted).');

/** A task the panel shows as going on, or with a request: after a new session it waits for the app to confirm it. */
export function needsConfirming(t: TaskView): boolean {
  return t.approval !== null || t.state === null || t.state === 'running' || t.state === 'waiting_approval' || t.state === 'paused';
}

/**
 * True while what is shown for an open task must not be trusted: no session
 * is open, or the app has not spoken of the task in the current one.
 */
/** How many changes of a task an undo would put back: its steps done that can be undone. */
export function undoableChanges(t: TaskView): number {
  return t.undoable ?? t.cards.filter((c) => c.reversible && c.status === 'done').length;
}

/** Newest first among a tab's tasks: the one started last, then by id so the order is fixed. */
export function newerFirst(a: TaskView, b: TaskView): number {
  return (b.startedAt ?? b.updatedAt) - (a.startedAt ?? a.updatedAt) || (a.task < b.task ? 1 : a.task > b.task ? -1 : 0);
}

/** How many of a tab's earlier tasks the side panel lists under its latest one. */
export const EARLIER_TASKS_SHOWN = 5;

/** The task is still going on (or the app has not said yet). */
export function taskActive(t: TaskView): boolean {
  return t.gone !== true && (t.state === null || t.state === 'running' || t.state === 'waiting_approval' || t.state === 'paused');
}

/**
 * Whether the side panel offers Undo for a task: it has ended, the app still
 * has it, and a step of it can be undone. Nothing goes to the app for a task
 * it no longer has; the app's History can undo it.
 */
export function canUndo(t: TaskView): boolean {
  return !taskActive(t) && t.gone !== true && undoableChanges(t) > 0;
}

export function unconfirmed(t: TaskView, session: string | null): boolean {
  return t.gone !== true && needsConfirming(t) && (session === null || t.session !== session);
}

/**
 * Something the user should know that is not part of a task: a reply that
 * was too large, a message that could not be passed on. Shown in the panel
 * of its tab (or every panel when `tab` is null) until dismissed.
 */
export type NoticeKind = 'oversize' | 'lost' | 'unreadable' | 'cut' | 'replaced' | 'not_sent' | 'model';
export interface Notice {
  id: number;
  at: number;
  tab: number | null;
  kind: NoticeKind;
  text: string;
}

export interface TabView {
  tab: number;
  /** What Galamay is doing for the chat now (see activity.ts); null when no task is active. */
  activity: Activity | null;
  provider: string;
  providerName: string;
  state: AdapterState;
  live: boolean;
  /** The chosen model's name as the page shows it, where the adapter reads one. */
  model?: string;
  /** A page file the user attached may still be in this chat's message box: Galamay sends nothing of its own. */
  pageFile?: boolean;
  /** What keeps Galamay from working on the page, when anything does. */
  problems: PageProblem[];
  /** What the user should know about the page while Galamay works on it. */
  notes: PageNote[];
  /** The last probe of the page said it does not look the way the site's adapter expects. */
  probeFailed?: boolean;
  /** Galamay is used in the conversation the page shows (mode `ask`: the user chose it). */
  inUse: boolean;
  /**
   * The processes the AI started in the chat the tab shows, as the app last
   * named them, and when that was (`at`, this computer's clock), so a running
   * one's time goes on locally. Display only.
   */
  processes: { list: ProcessEntry[]; at: number } | null;
  /** Why a program of this tab was not stopped from here. */
  processNote?: { process: string; text: string };
  /** The programs a Stop was sent for and the app has not answered yet. */
  stopping?: string[];
  /** What the user lets the chat the tab shows do, as the app last said; null while it has not. Display only. */
  limits: ChatLimits | null;
}

/**
 * How Galamay works in this browser. `every` (the default on a new install):
 * in every chat of the supported sites. `ask`: only in a chat the user
 * chooses in the side panel ("Use Galamay in this chat"); in any other chat it leaves the page
 * alone, as when off. `off`: it leaves every chat page alone.
 */
export const MODES = ['every', 'ask', 'off'] as const;
export type Mode = (typeof MODES)[number];

/**
 * What the user set in the side panel. Kept in `chrome.storage.local`, so it
 * outlives a browser restart.
 */
/** The attachment settings of the desktop app (protocol section 3, `settings`). */
export interface AppSettings {
  longResultsAsFile: boolean;
  aiAttachments: boolean;
}

/** A saved prompt as the side panel lists it: its name and what it asks, in one line. */
export interface PromptView {
  name: string;
  line: string;
}

export interface Settings {
  mode: Mode;
  /** Providers (ids) on whose sites Galamay is switched off while it is on elsewhere. */
  offSites: string[];
  /** Galamay's own text in the chat (the instruction block, results) is shown as a one-line chip with Show (the default). */
  collapse: boolean;
  /** Galamay presses Skip on a site's "which reply is better" question, so the task goes on (the default). */
  skipCard: boolean;
  /** Shortest time between Galamay's messages, in ms, by provider id; a site not named here has 2 s. */
  pacing: Record<string, number>;
}

export function defaultSettings(): Settings {
  return { mode: 'every', offSites: [], collapse: true, skipCard: true, pacing: {} };
}

/** How Galamay works on pages of `provider` with these settings: off on a site switched off, whatever the mode. */
export function modeOn(settings: Settings, provider: string): Mode {
  return settings.offSites.includes(provider) ? 'off' : settings.mode;
}

/** Whether Galamay works in a chat of `provider`: in every chat, or in this one because the user chose it. */
export function activeOn(settings: Settings, provider: string, inUse: boolean): boolean {
  const mode = modeOn(settings, provider);
  return mode === 'every' || (mode === 'ask' && inUse);
}

export interface Snapshot {
  link: LinkStatus;
  settings: Settings;
  build: 'production' | 'development';
  /** `attach`: whether attaching files on the site was confirmed on the live site, or only tried by a recorded or generic way. `url`: where a new chat is opened. */
  providers: Array<{ id: string; name: string; attach?: 'unconfirmed' | 'verified' | 'none'; url?: string }>;
  tabs: TabView[];
  tasks: TaskView[];
  /** The last error the app reported that was not tied to a task. */
  lastError: string | null;
  /** Frames from the app that failed validation and were dropped since the worker started. */
  dropped: number;
  /** How the app's system writes paths, from its last `welcome`. */
  pathStyle: PathStyle;
  /** Messages for the app kept until it is connected. */
  waiting: number;
  notices: Notice[];
  /** The current link session (see `TaskView.session`), or null when no session is open. */
  session: string | null;
  /**
   * The app's approval mode (docs/protocol.md section 7, "Approval modes"),
   * from its newest `mode` in this session; null until the first one. Kept
   * in memory only: it is the app's, and it says it again after each `welcome`.
   */
  approvalMode: ApprovalMode | null;
  /** The app's attachment settings (`settings`), from its newest message in this session; null until the first. */
  appSettings: AppSettings | null;
  /** The user's saved prompts. */
  prompts: PromptView[];
  /** A lower mode was asked for and the app has not answered yet. */
  modePending: boolean;
  /** What came of the last change of mode asked here, when it was not done. */
  modeNote: string | null;
  /** The app has a newer extension than this one and this one did not become it by itself (src/background/app-copy.ts). */
  update?: UpdateNote;
}

export type BgToPanel =
  | { k: 'snapshot'; snapshot: Snapshot }
  | { k: 'pair_result'; req: number; result: PairResult }
  /** What an `attach_page` came to: null when the file is in the message box. */
  | { k: 'attach_result'; req: number; error: string | null }
  /** Something asked of the background was not done; `note` when nothing went wrong (it was answered elsewhere already). */
  | { k: 'refused'; what: string; why: string; note?: boolean };

/**
 * Whether the side panel may ask for `to`: only a mode below the one in
 * force, toward manual (section 7, "Approval modes"). Never while the mode is
 * not known.
 */
export function mayLowerMode(inForce: ApprovalMode | null, to: ApprovalMode): boolean {
  return inForce !== null && APPROVAL_MODES.indexOf(to) < APPROVAL_MODES.indexOf(inForce);
}

// ---- validators --------------------------------------------------------------

type Obj = Record<string, unknown>;
const isObj = (x: unknown): x is Obj => typeof x === 'object' && x !== null && !Array.isArray(x);

/** The name of a file "Attach a page" makes (src/shared/attach-page.ts): plain characters, a text file. */
const isAttachName = (x: unknown): x is string => typeof x === 'string' && x.length <= 80 && /^[A-Za-z0-9.-]+\.txt$/.test(x);

/** A `say` for one conversation; null when the conversation is not one. */
const sayIn = (rid: string, text: string, c: Conv | null, now: boolean): BgToContent | null => (c ? { k: 'say', rid, text, conv: c, ...(now ? { now: true } : {}) } : null);
const isStr = (x: unknown, max = MAX_TEXT): x is string => typeof x === 'string' && x.length <= max;
const isChatId = (x: unknown): x is string | null => x === null || (typeof x === 'string' && x.length > 0 && x.length <= 256);
const isTurn = (x: unknown): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= 1;
const isState = (x: unknown): x is AdapterState => typeof x === 'string' && (ADAPTER_STATES as readonly string[]).includes(x);
const isTask = (x: unknown): x is string => typeof x === 'string' && x.length > 0 && x.length <= 256;
const isCount = (x: unknown): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= 0;
const isMode = (x: unknown): x is Mode => typeof x === 'string' && (MODES as readonly string[]).includes(x);

/** Page problems from a content script: absent is none; anything not on the list makes the message invalid. */
function problemList(x: unknown): PageProblem[] | null {
  if (x === undefined) return [];
  if (!Array.isArray(x) || x.length > PAGE_PROBLEMS.length) return null;
  const out: PageProblem[] = [];
  for (const p of x as unknown[]) {
    if (typeof p !== 'string' || !(PAGE_PROBLEMS as readonly string[]).includes(p)) return null;
    if (!out.includes(p as PageProblem)) out.push(p as PageProblem);
  }
  return out;
}

/** Page notes from a content script: absent is none; anything not on the list makes the message invalid. */
function noteList(x: unknown): PageNote[] | null {
  if (x === undefined) return [];
  if (!Array.isArray(x) || x.length > PAGE_NOTES.length) return null;
  const out: PageNote[] = [];
  for (const p of x as unknown[]) {
    if (typeof p !== 'string' || !(PAGE_NOTES as readonly string[]).includes(p)) return null;
    if (!out.includes(p as PageNote)) out.push(p as PageNote);
  }
  return out;
}

/** The checks of a probe from a content script: at most one per name, counts in range; null when anything else. */
function probeChecks(x: unknown): ProbeCheck[] | null {
  if (!Array.isArray(x) || x.length > PROBE_CHECK_NAMES.length) return null;
  const out: ProbeCheck[] = [];
  for (const c of x as unknown[]) {
    if (!isObj(c)) return null;
    const name = c['name'];
    const found = c['found'];
    if (typeof name !== 'string' || !(PROBE_CHECK_NAMES as readonly string[]).includes(name)) return null;
    if (typeof found !== 'number' || !Number.isSafeInteger(found) || found < 0 || found > PROBE_FOUND_MAX) return null;
    if (out.some((o) => o.name === name)) return null;
    out.push({ name: name as ProbeCheck['name'], found });
  }
  return out;
}

/** A session token: random, and already in the form of a wire `chat` value. */
export const SESSION_PATTERN = /^[A-Za-z0-9_-]{16,64}$/;

function conv(x: Obj): Conv | null {
  const chatId = x['chatId'];
  const session = x['session'];
  if (!isChatId(chatId) || typeof session !== 'string' || !SESSION_PATTERN.test(session)) return null;
  return { chatId, session };
}

/** Validates a message from a content script. Returns null when it is not acceptable. */
export function parseContentMessage(x: unknown): ContentToBg | null {
  if (!isObj(x)) return null;
  switch (x['k']) {
    case 'hello': {
      const c = conv(x);
      const inflight = x['inflight'];
      if (!c || !isState(x['state']) || !Array.isArray(inflight) || inflight.length > 1000) return null;
      if (!inflight.every((key) => isStr(key, MAX_KEY))) return null;
      const lost = x['lost'] === undefined ? 0 : x['lost'];
      if (!isCount(lost)) return null;
      const problems = problemList(x['problems']);
      const notes = noteList(x['notes']);
      if (problems === null || notes === null) return null;
      return { k: 'hello', ...c, state: x['state'], inflight: inflight.slice(), lost, problems, notes };
    }
    case 'state': {
      const c = conv(x);
      const problems = problemList(x['problems']);
      const notes = noteList(x['notes']);
      return c && isState(x['state']) && problems !== null && notes !== null ? { k: 'state', ...c, state: x['state'], problems, notes } : null;
    }
    case 'user_message': {
      const c = conv(x);
      if (x['own'] !== undefined && x['own'] !== true) return null;
      return c && isStr(x['text']) && isTurn(x['turn']) ? { k: 'user_message', ...c, text: x['text'], turn: x['turn'], ...(x['own'] === true ? { own: true } : {}) } : null;
    }
    case 'expect': {
      const c = conv(x);
      return c && isTurn(x['turn']) ? { k: 'expect', ...c, turn: x['turn'] } : null;
    }
    case 'assistant_done': {
      const c = conv(x);
      const text = x['text'];
      const chars = x['chars'];
      if (!c || !isTurn(x['turn']) || typeof x['complete'] !== 'boolean' || !isCount(chars)) return null;
      if (x['again'] !== undefined && x['again'] !== true) return null;
      const again = x['again'] === true ? { again: true } : {};
      // Text over the limit is never carried; only its length is.
      if (text === null) return chars > REPLY_MAX_CHARS ? { k: 'assistant_done', ...c, turn: x['turn'], text: null, chars, complete: x['complete'], ...again } : null;
      return isStr(text) ? { k: 'assistant_done', ...c, turn: x['turn'], text, chars: text.length, complete: x['complete'], ...again } : null;
    }
    case 'reply_unread': {
      const c = conv(x);
      return c && isTurn(x['turn']) ? { k: 'reply_unread', ...c, turn: x['turn'] } : null;
    }
    case 'delivery': {
      if (!isStr(x['rid'], 128) || !isStr(x['key'], MAX_KEY) || typeof x['ok'] !== 'boolean') return null;
      const m: ContentToBg = { k: 'delivery', rid: x['rid'], key: x['key'], ok: x['ok'] };
      if (x['error'] !== undefined) {
        if (!isStr(x['error'], 512)) return null;
        m.error = x['error'];
      }
      return m;
    }
    case 'instructions_delivered':
      return isChatId(x['chatId']) && x['chatId'] !== null && isStr(x['hash'], 64)
        ? { k: 'instructions_delivered', chatId: x['chatId'], hash: x['hash'] }
        : null;
    case 'instructions_again':
      return isChatId(x['chatId']) && x['chatId'] !== null ? { k: 'instructions_again', chatId: x['chatId'] } : null;
    case 'stop':
      return { k: 'stop' };
    case 'insert_failed':
      return { k: 'insert_failed' };
    case 'send_blocked': {
      const reason = x['reason'];
      return typeof reason === 'string' && (SEND_BLOCKED as readonly string[]).includes(reason)
        ? { k: 'send_blocked', reason: reason as SendBlocked }
        : null;
    }
    case 'in_use':
      return typeof x['on'] === 'boolean' && isChatId(x['chatId']) && typeof x['remember'] === 'boolean'
        ? { k: 'in_use', on: x['on'], chatId: x['chatId'], remember: x['remember'] }
        : null;
    case 'probe_result': {
      const rid = x['rid'];
      const checks = probeChecks(x['checks']);
      const chars = x['composerChars'];
      if (rid !== null && !isStr(rid, 128)) return null;
      if (checks === null || typeof x['ok'] !== 'boolean' || typeof x['busy'] !== 'boolean') return null;
      if (typeof chars !== 'number' || !Number.isSafeInteger(chars) || chars < 0 || chars > PROBE_COMPOSER_CHARS_MAX) return null;
      // The trace is checked again here, entry by entry: one that is not fixed words and numbers is dropped, never passed on.
      return { k: 'probe_result', rid, ok: x['ok'], checks, busy: x['busy'], composerChars: chars, ...(x['trace'] !== undefined ? { trace: cleanTrace(x['trace']) } : {}) };
    }
    case 'page_file':
      return typeof x['waiting'] === 'boolean' ? { k: 'page_file', waiting: x['waiting'] } : null;
    case 'attach_result': {
      const { rid, error } = x;
      return isStr(rid, 128) && rid !== '' && (error === null || isStr(error, 1024)) ? { k: 'attach_result', rid, error } : null;
    }
    case 'say_result': {
      if (!isStr(x['rid'], 128) || x['rid'] === '' || typeof x['ok'] !== 'boolean') return null;
      if (x['error'] === undefined) return { k: 'say_result', rid: x['rid'], ok: x['ok'] };
      return isStr(x['error'], 512) ? { k: 'say_result', rid: x['rid'], ok: x['ok'], error: x['error'] } : null;
    }
    case 'title':
      return isStr(x['title'], 120) ? { k: 'title', title: x['title'] } : null;
    case 'page': {
      const mode = x['mode'];
      if (typeof x['hidden'] !== 'boolean') return null;
      if (mode !== null && !(typeof mode === 'string' && (SITE_MODES as readonly string[]).includes(mode))) return null;
      const model = x['model'];
      if (model !== null && !isStr(model, 4 * CHAT_MODEL_CHARS)) return null;
      return { k: 'page', hidden: x['hidden'], mode: mode as SiteMode | null, model };
    }
    case 'mode_result': {
      const { result, mode } = x;
      if (!isStr(x['rid'], 128) || x['rid'] === '') return null;
      if (typeof result !== 'string' || !(PAGE_MODE_RESULTS as readonly string[]).includes(result)) return null;
      if (mode !== null && !(typeof mode === 'string' && (SITE_MODES as readonly string[]).includes(mode))) return null;
      return { k: 'mode_result', rid: x['rid'], result: result as PageModeResult, mode: mode as SiteMode | null };
    }
    case 'held':
    case 'parked':
      return isStr(x['key'], MAX_KEY) && typeof x['on'] === 'boolean' ? { k: x['k'], key: x['key'], on: x['on'] } : null;
    case 'resend': {
      const { at, attempt, of } = x;
      const timeOk = at === null || (typeof at === 'number' && Number.isFinite(at) && at >= 0);
      return timeOk && isCount(attempt) && isCount(of) && of >= 1 && of <= 10 && attempt <= of ? { k: 'resend', at, attempt, of } : null;
    }
    default:
      return null;
  }
}

/** Validates a message from the side panel or the pairing page. */
export function parsePanelMessage(x: unknown): PanelToBg | null {
  if (!isObj(x)) return null;
  switch (x['k']) {
    case 'subscribe':
    case 'unpair':
    case 'reconnect':
    case 'update_note_seen':
      return { k: x['k'] };
    case 'decision': {
      const raw = x['calls'];
      if (!isTask(x['task']) || !Array.isArray(raw) || raw.length === 0 || raw.length > 50) return null;
      const calls: DecidedCall[] = [];
      for (const c of raw as unknown[]) {
        if (!isObj(c)) return null;
        const id = c['call_id'];
        const preview = c['preview'];
        if (typeof id !== 'string' || id.length === 0 || id.length > 4096) return null;
        if (typeof preview !== 'string' || !isB64Value(preview)) return null;
        calls.push({ call_id: id, preview });
      }
      if (new Set(calls.map((c) => c.call_id)).size !== calls.length) return null;
      if (typeof x['allow'] !== 'boolean') return null;
      const remember = x['remember'];
      if (typeof remember !== 'string' || !(REMEMBER as readonly string[]).includes(remember)) return null;
      return { k: 'decision', task: x['task'], calls, allow: x['allow'], remember: remember as Remember };
    }
    case 'dismiss':
      return isCount(x['id']) ? { k: 'dismiss', id: x['id'] } : null;
    case 'mode':
      return isMode(x['mode']) ? { k: 'mode', mode: x['mode'] } : null;
    case 'switch': {
      const provider = x['provider'];
      return typeof x['on'] === 'boolean' && isStr(provider, MAX_PROVIDER) && provider !== '' ? { k: 'switch', on: x['on'], provider } : null;
    }
    case 'use':
      return typeof x['tab'] === 'number' && Number.isSafeInteger(x['tab']) && x['tab'] >= 0 && typeof x['on'] === 'boolean'
        ? { k: 'use', tab: x['tab'], on: x['on'] }
        : null;
    case 'collapse':
      return typeof x['on'] === 'boolean' ? { k: 'collapse', on: x['on'] } : null;
    case 'skip_card':
      return typeof x['on'] === 'boolean' ? { k: 'skip_card', on: x['on'] } : null;
    case 'pacing': {
      const provider = x['provider'];
      const ms = x['ms'];
      return typeof ms === 'number' && Number.isFinite(ms) && ms >= 0 && ms <= 60_000 && isStr(provider, MAX_PROVIDER) && provider !== ''
        ? { k: 'pacing', provider, ms }
        : null;
    }
    case 'again':
      return typeof x['tab'] === 'number' && Number.isSafeInteger(x['tab']) && x['tab'] >= 0 ? { k: 'again', tab: x['tab'] } : null;
    case 'insert':
      return typeof x['tab'] === 'number' && Number.isSafeInteger(x['tab']) && x['tab'] >= 0 && isStr(x['name'], PROMPT_NAME_CHARS) ? { k: 'insert', tab: x['tab'], name: x['name'] } : null;
    case 'probe':
      return typeof x['tab'] === 'number' && Number.isSafeInteger(x['tab']) && x['tab'] >= 0 ? { k: 'probe', tab: x['tab'] } : null;
    case 'page_access': {
      const { id, open } = x;
      return isStr(id, 64) && /^[A-Za-z0-9-]+$/.test(id) && typeof open === 'boolean' ? { k: 'page_access', id, open } : null;
    }
    case 'file_gone':
      return typeof x['tab'] === 'number' && Number.isSafeInteger(x['tab']) && x['tab'] >= 0 ? { k: 'file_gone', tab: x['tab'] } : null;
    case 'stop_process':
      return typeof x['tab'] === 'number' && Number.isSafeInteger(x['tab']) && x['tab'] >= 0 && isStr(x['process'], PROCESS_ID_CHARS) && x['process'] !== ''
        ? { k: 'stop_process', tab: x['tab'], process: x['process'] }
        : null;
    case 'attach_page': {
      const { req, tab, name, text } = x;
      return Number.isSafeInteger(req) && typeof tab === 'number' && Number.isSafeInteger(tab) && tab >= 0 && isAttachName(name) && isStr(text, PAGES_FILE_CHARS_MAX)
        ? { k: 'attach_page', req: req as number, tab, name, text }
        : null;
    }
    case 'send_now':
      return typeof x['tab'] === 'number' && Number.isSafeInteger(x['tab']) && x['tab'] >= 0 ? { k: 'send_now', tab: x['tab'] } : null;
    case 'continue':
      return isStr(x['task'], 64) ? { k: 'continue', task: x['task'] } : null;
    case 'stop_call':
      return isStr(x['task'], 64) && isStr(x['callId'], 64) && x['callId'] !== '' ? { k: 'stop_call', task: x['task'], callId: x['callId'] } : null;
    case 'set_mode':
      return typeof x['mode'] === 'string' && (APPROVAL_MODES as readonly string[]).includes(x['mode']) ? { k: 'set_mode', mode: x['mode'] as ApprovalMode } : null;
    case 'stop':
    case 'undo':
      return isTask(x['task']) ? { k: x['k'], task: x['task'] } : null;
    case 'pair':
      return typeof x['code'] === 'string' && /^\d{6}$/.test(x['code']) && Number.isSafeInteger(x['req'])
        ? { k: 'pair', code: x['code'], req: x['req'] as number }
        : null;
    default:
      return null;
  }
}

function savedPrompt(x: unknown): SavedPrompt | null {
  // Two UTF-16 units at most for a character.
  return isObj(x) && isStr(x['name'], PROMPT_NAME_CHARS) && isStr(x['text'], 2 * PROMPT_CHARS) ? { name: x['name'], text: x['text'] } : null;
}

/** Chat ids, at most `MAX_CHOSEN`; anything else is left out. */
function chosenIds(x: unknown[]): string[] {
  return x.filter((c): c is string => isChatId(c) && c !== null).slice(0, MAX_CHOSEN);
}

/** A map of conversation key -> turn; anything else in it is left out. */
function turnMap(x: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (!isObj(x)) return out;
  for (const [key, v] of Object.entries(x)) if (key.length <= 300 && isTurn(v)) out[key] = v;
  return out;
}

/** Validates a message from the background worker, as seen by a content script. */
export function parseBgToContent(x: unknown): BgToContent | null {
  if (!isObj(x)) return null;
  switch (x['k']) {
    case 'init': {
      const instructions = x['instructions'];
      if (instructions !== null && !isStr(instructions)) return null;
      const delivered = x['delivered'];
      const reported = x['reported'];
      if (!isObj(delivered) || !isObj(reported)) return null;
      const d: Record<string, string> = {};
      for (const [key, v] of Object.entries(delivered)) if (typeof v === 'string') d[key] = v;
      const r: Record<string, number> = {};
      for (const [key, v] of Object.entries(reported)) if (isTurn(v)) r[key] = v;
      const e = x['expect'];
      const expect = isObj(e) && isStr(e['key'], 300) && isTurn(e['turn']) ? { key: e['key'], turn: e['turn'] } : null;
      // A mode that is not said does nothing until the user chooses a chat.
      const mode = isMode(x['mode']) ? x['mode'] : 'ask';
      const chosen = Array.isArray(x['chosen']) ? chosenIds(x['chosen']) : [];
      return { k: 'init', instructions, delivered: d, expect, reported: r, turns: turnMap(x['turns']), mode, chosen, collapse: x['collapse'] !== false, skipCard: x['skipCard'] !== false };
    }
    case 'turns':
      return { k: 'turns', turns: turnMap(x['turns']) };
    case 'instructions':
      return isStr(x['text']) ? { k: 'instructions', text: x['text'] } : null;
    case 'send_text':
      if (!(isStr(x['rid'], 128) && isStr(x['key'], MAX_KEY) && isStr(x['text']))) return null;
      if (x['task'] !== undefined && !isStr(x['task'], 64)) return null;
      if (x['session'] !== undefined && !isStr(x['session'], 128)) return null;
      {
        const send = {
          k: 'send_text' as const,
          rid: x['rid'],
          key: x['key'],
          text: x['text'],
          ...(typeof x['task'] === 'string' ? { task: x['task'] } : {}),
          ...(typeof x['session'] === 'string' ? { session: x['session'] } : {}),
        };
        if (x['files'] === undefined) return send;
        return typeof x['files'] === 'number' && Number.isInteger(x['files']) && x['files'] >= 1 && x['files'] <= ATTACHMENTS_MAX ? { ...send, files: x['files'] } : null;
      }
    case 'file': {
      const { key, index, name, mime, b64 } = x;
      return isStr(key, MAX_KEY) &&
        typeof index === 'number' &&
        Number.isInteger(index) &&
        index >= 0 &&
        index < ATTACHMENTS_MAX &&
        isStr(name, ATTACHMENT_NAME_CHARS) &&
        isStr(mime, ATTACHMENT_MIME_CHARS) &&
        isStr(b64, Math.ceil(ATTACHMENT_BYTES_MAX / 3) * 4)
        ? { k: 'file', key, index, name, mime, b64 }
        : null;
    }
    case 'file_gone':
      return { k: 'file_gone' };
    case 'attach': {
      const { rid, name, text } = x;
      return isStr(rid, 128) && rid !== '' && isAttachName(name) && isStr(text, PAGES_FILE_CHARS_MAX) ? { k: 'attach', rid, name, text } : null;
    }
    case 'stop_reply':
      return { k: 'stop_reply' };
    case 'chip': {
      const { word, count, need } = x;
      if (typeof word !== 'string' || !(CHIP_WORDS as readonly string[]).includes(word)) return null;
      if (need !== undefined && !(CHIP_NEEDS as readonly unknown[]).includes(need)) return null;
      const chip = { k: 'chip' as const, word: word as ChipWord, ...(need === undefined ? {} : { need: need as ChipNeed }) };
      if (count === undefined) return chip;
      return isObj(count) && isCount(count['done']) && isCount(count['total']) && count['done'] <= count['total']
        ? { ...chip, count: { done: count['done'], total: count['total'] } }
        : null;
    }
    case 'mode':
      return isMode(x['mode']) ? { k: 'mode', mode: x['mode'] } : null;
    case 'use':
      return typeof x['on'] === 'boolean' ? { k: 'use', on: x['on'] } : null;
    case 'chosen':
      return Array.isArray(x['ids']) ? { k: 'chosen', ids: chosenIds(x['ids']) } : null;
    case 'collapse':
      return typeof x['on'] === 'boolean' ? { k: 'collapse', on: x['on'] } : null;
    case 'skip_card':
      return typeof x['on'] === 'boolean' ? { k: 'skip_card', on: x['on'] } : null;
    case 'again':
      return { k: 'again' };
    case 'language': {
      const { code, texts } = x;
      if (typeof code !== 'string' || !/^[A-Za-z]{2,8}(-[A-Za-z0-9]{2,8})*$/.test(code) || typeof texts !== 'object' || texts === null || Array.isArray(texts)) return null;
      const good = Object.values(texts).every((t) => typeof t === 'string' || (Array.isArray(t) && t.every((f) => typeof f === 'string')));
      return good ? { k: 'language', code, texts: texts as Catalog } : null;
    }
    case 'prompts': {
      if (!Array.isArray(x['list']) || x['list'].length > PROMPTS_MAX) return null;
      const list = x['list'].map(savedPrompt);
      return list.every((p) => p !== null) ? { k: 'prompts', list } : null;
    }
    case 'insert': {
      const prompt = savedPrompt(x['prompt']);
      return prompt === null ? null : { k: 'insert', prompt };
    }
    case 'activity':
      return x['a'] === null ? { k: 'activity', a: null } : ((a) => (a === null ? null : { k: 'activity' as const, a }))(readActivity(x['a']));
    case 'send_typed':
      return { k: 'send_typed' };
    case 'probe':
      return isStr(x['rid'], 128) && x['rid'] !== '' ? { k: 'probe', rid: x['rid'], ...(x['trace'] === true ? { trace: true as const } : {}) } : null;
    case 'say':
      // At most 8,000 characters, 16,000 UTF-16 units: the app's own limit.
      if (!isStr(x['rid'], 128) || x['rid'] === '' || !isStr(x['text'], 16_000) || x['text'] === '') return null;
      if (x['now'] !== undefined && x['now'] !== true) return null;
      if (x['conv'] === undefined) return { k: 'say', rid: x['rid'], text: x['text'], ...(x['now'] === true ? { now: true } : {}) };
      return isObj(x['conv']) ? sayIn(x['rid'], x['text'], conv(x['conv']), x['now'] === true) : null;
    case 'set_mode': {
      const mode = x['mode'];
      if (!isStr(x['rid'], 128) || x['rid'] === '' || typeof x['anyChat'] !== 'boolean') return null;
      return typeof mode === 'string' && (SITE_MODES as readonly string[]).includes(mode) ? { k: 'set_mode', rid: x['rid'], mode: mode as SiteMode, anyChat: x['anyChat'] } : null;
    }
    default:
      return null;
  }
}

/**
 * Key used to recognise "the same conversation" in persisted maps: the
 * provider's chat id when the page has one, otherwise the session token
 * (prefixed so the two can never collide).
 */
export function chatKey(c: Conv): string {
  return c.chatId ?? `~${c.session}`;
}

/** A new session token: 22 random characters from A-Z a-z 0-9 _ -. */
export function newSession(): string {
  const bytes = new Uint8Array(22);
  crypto.getRandomValues(bytes);
  const abc = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-';
  let s = '';
  for (const b of bytes) s += abc.charAt(b & 63);
  return s;
}
