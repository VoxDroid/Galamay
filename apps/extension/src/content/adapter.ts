/**
 * The shared chat adapter. One class serves every provider; the provider is
 * a data object (`ProviderSpec`) of selectors and settings.
 *
 * Contract (concept doc, "Provider adapters"):
 *   send(text)      type into the composer and press send
 *   onStream        the reply as it is written
 *   onDone          the finished reply as markdown
 *   state()         ready | busy | signed_out | message_cap | captcha | needs_user | error
 *   newChat(), stop()
 *
 * End of reply is driven by DOM mutations and the stop button, not by page
 * timers: background tabs throttle timers, but mutation observer callbacks
 * still run. Timers are only a fallback (settle time for providers without a
 * "reply finished" marker) and the stall alarm.
 *
 * The page is hostile. The adapter never reads or writes `window` properties
 * of the page, never listens to `postMessage`, and only reacts to user input
 * events whose `isTrusted` flag is set by the browser.
 *
 * Which message is which is decided by element, never by position: a page
 * may load older messages above, draw the whole list again, or keep only
 * part of it. A user message is new only when it appears below the last one
 * already seen (by element, or by the provider's message id where the spec
 * names one). A reply is the first assistant message after the message that
 * asked for it, and once found it is followed as that element (or that id).
 * Its turn number is fixed when it is asked for and never counted again.
 *
 * Switched off (`setActive(false)`), the adapter leaves the page alone: no
 * listeners on the user's keys and clicks, no observer, nothing read or
 * reported, nothing typed. Typing of Galamay's own already under way is
 * finished first, so nothing half-typed stays in the composer.
 */
import { ATTACH_WORDS } from '../background/attachments.ts';
import { ATTACH_TIMES, WAY_WORDS, attachGeneric, type AttachTimes } from './attach.ts';

/** How long a send waits for the send button while its files upload. */
const UPLOAD_WAIT_MS = 60_000;
import { keepNewest } from '../shared/keep-newest.ts';
import { ATTACHMENTS_MAX } from '../shared/protocol.ts';
import type { AdapterState, SavedPrompt } from '../shared/protocol.ts';
import { expandPrompt, fillPrompt } from '../shared/prompts.ts';
import { cleanModelName } from '../shared/model-name.ts';
import { specForVariant, specRegExp, type AttachSpec, type Insertion, type ProviderSpec, type SiteMode, type SpecVariant } from '../providers/spec.ts';
import { codeLost, firstTextLine, keepWholeCode, readCodeBox, readEditable, readReply, toPlainText } from './extract.ts';
import { Fold, unescaped } from './fold.ts';
import { PageHold } from './page-hold.ts';
import { Trace, shortId, type TraceEntry } from './trace.ts';
import type { MarkUrls } from './mark.ts';
import { orderedChecks, PROBE_MESSAGES_MIN_CHARS, type PageReading } from '../shared/probe.ts';
import { endsAlike, looksLikeSent } from '../shared/own-text.ts';
import { isAutomatic } from '../shared/automatic.ts';
import {
  InstructionGate,
  composeWithInstructions,
  startsWithBlock,
  stripInstructions,
  type DeliveryRecord,
} from './instructions.ts';
import { INSTRUCTIONS_START, PAGE_FILE_HELD, SWITCHED_OFF, chatKey, newSession, type Conv, type PageNote, type PageProblem } from '../shared/internal.ts';

export interface Reply {
  turn: number;
  text: string;
  complete: boolean;
  /**
   * The reply replaces one already reported for this turn: the page wrote a
   * new reply without a new message (the user regenerated it, edited the
   * message that asked, or continued a cut-off reply). It is reported with
   * the turn it replaces, never a new one, so the engine knows the turn and
   * does not run its calls again.
   */
  again?: boolean;
}

export interface AdapterHooks {
  onState?(state: AdapterState): void;
  /** The user sent a message. `turn` is the assistant turn that will answer it. */
  /** `own` when it is a message the app sent by itself (a `say` with `now`), which is not the user's act. */
  onUserMessage?(text: string, turn: number, own?: true): void;
  /** Text sent by `send()` went out; a reply for `turn` is expected. */
  onExpect?(turn: number): void;
  onStream?(turn: number, text: string): void;
  onDone?(reply: Reply): void;
  /** The reply for `turn` finished with a code block that could not be read whole (`CodeBlockRule.redrawn`): `onDone` is not called for it. */
  onUnreadCode?(turn: number): void;
  /**
   * The page shows another conversation, or (`previous === next`) a new one
   * in place of the one shown. `carried`: a chat without an id just got its
   * id and is the same conversation, with a message sent in it.
   */
  onChatChanged?(previous: string | null, next: string | null, carried: boolean): void;
  onInstructionsDelivered?(record: DeliveryRecord): void;
  /**
   * A message the user sent could not get the instruction block in front of
   * it as text (`not_inserted`), or the site made it an attachment
   * (`pasted_as_attachment`). The user's text was put back and nothing went
   * out.
   */
  onUserSendFailed?(reason: UserSendFailure): void;
  /**
   * A send of Galamay's was pressed in a background tab and the site has not
   * drawn it (`on`): whether it took it shows when the tab is looked at. Off
   * once that is known, right before `send()` answers.
   */
  onSendParked?(key: string, on: boolean): void;
  /** Whether a page file the user attached may be in the message box of the chat shown now (see `pageFileWaiting`). */
  onPageFile?(waiting: boolean): void;
}

export type UserSendFailure = 'not_inserted' | 'pasted_as_attachment';

export interface AdapterOptions {
  /** Tests only: jsdom cannot make trusted events. The content script never passes it. */
  isTrusted?: (e: Event) => boolean;
  /** The extension URLs of the Galamay mark the collapse chips show. */
  markUrls?: MarkUrls | undefined;
  /** Tests only: shorter waits for the generic attach chain. */
  attachTimes?: AttachTimes;
}

/** A site's recorded way of taking files. */
type AttachRecipe = Exclude<AttachSpec, string>;

export type SendResult = { ok: true } | { ok: false; error: string };

/** How long a trusted send action (Enter or a click on send) counts as the reason for a new user message. */
const USER_INTENT_MS = 15_000;
/** After that, a slow page may still draw the message: how long it is then known, by a stricter rule (see `latePress`). */
const LATE_PRESS_MS = 10 * 60_000;
/** How long text Galamay typed but could not see sent is still recognised as its own when it goes out later. */
const OWN_KEEP_MS = 30 * 60_000;
/** A press of the send button the page did not act on is repeated after this long, up to `SEND_PRESSES` presses. */
const SEND_REPRESS_MS = 5000;
const SEND_PRESSES = 2;
/** How long a press is waited for in all. */
const SEND_WAIT_MS = 10_000;
/**
 * The same two for a page that was in the background or frozen since the press.
 * It may act on the press much later, with the text still in the box until
 * then: Gemini did (2026-12-25), and made a chat of each of three presses.
 */
export const SEND_SLOW_REPRESS_MS = 20_000;
export const SEND_SLOW_WAIT_MS = 28_000;
/** How often a page that was pressed is looked at; a look that comes `SEND_LATE_MS` too late tells a frozen page. */
const SEND_LOOK_MS = 500;
const SEND_LATE_MS = 400;
/** How long one wait for a background tab to be shown lasts before the page is looked at anyway. */
const PARKED_LOOK_MS = 60_000;
/** Message ids remembered as seen, per page. */
const SEEN_IDS_MAX = 5000;
/** How long a new user message that matched nothing is looked at again when its text changes (see `watchLate`). */
const LATE_TEXT_MS = 5000;
/** At most this many such messages are watched at once. */
const LATE_MAX = 20;
/**
 * A site that keeps only the start of a long message in the page, and shows
 * its own "show more" control for the rest (`userText.cut`), is told from a
 * message of someone else only by that start. The start counts as the text
 * Galamay sent only when it holds at least this many characters, compared as
 * the site's match mode compares (white space gone, or letters and digits
 * only). A shorter start says too little: it could be any message that opens
 * with the same words.
 */
export const OWN_TEXT_CUT_MIN_CHARS = 2000;
/**
 * A new chat that gets its id while the message sent in it is not found on
 * the page is not called another conversation at once: the page may draw the
 * row again and fill its text a moment later. The judgement waits at most
 * this long (looked at again on every change and every `JUDGE_EVERY_MS`).
 */
export const ID_JUDGEMENT_MS = 4000;
/** How often a judgement still open is looked at again when the page changes nothing. */
const JUDGE_EVERY_MS = 250;
/** Files handed over just before the page went on to another chat: how long they are looked for there. */
const FOLLOWED_FILES_MS = 5000;
/** How long an id is judged while the page shows no message text at all: another chat may still be loading. */
export const ID_BLANK_MS = 15_000;
/** How often the page is looked at for a finished reply that was not reported (`recheck`). */
export const RECHECK_MS = 3000;
/** A message sent must be at least this old before a reply found by the recheck is reported. */
export const RECHECK_AFTER_MS = 5000;
/**
 * A missing part of the page (the message box, the list of messages) is
 * reported as a problem only when it stays missing this long: a page may
 * draw its parts again for a moment. A page that is not a chat page of the
 * site, or a design of the site that is not supported, is reported at once.
 */
export const PROBLEM_HOLD_MS = 1500;
/** Soon after the tab comes to the front, the page is read once more (the recheck needs two readings that agree). */
export const SHOWN_RECHECK_MS = 300;
/**
 * A message the site has taken (the message box is empty and the address got
 * its chat id, or the stop control showed) but not drawn yet is waited for
 * this long in all, counted from the start of the send, before the send is
 * answered as not sent. The engine counts a send as unanswered after 30 s
 * (`DELIVERY_TIMEOUT`), so the answer must come before that.
 */
export const SEND_TAKEN_WAIT_MS = 28_000;
/** The `say` error for a message the page took but did not show in the time given, because the tab is in the background: it is in the chat and is not typed again. */
export const TAKEN_TAB_HIDDEN = 'taken_tab_hidden';
/** How long such a message is still taken as the one sent when its row is drawn: from the press, or from when the tab is shown. */
const SEND_TAKEN_KEEP_MS = 60_000;
/**
 * A reply is reported only once its text has been the same this long (a page
 * may fill a code box a moment after it shows the reply as finished).
 */
export const REPLY_SETTLE_MS = 1200;
/** While a page file is held for, the page is looked at this often, also with Galamay off. */
const HOLD_LOOK_MS = 1000;
/** A list of messages scrolled no further than this from its newest end is at it. */
const AT_END_PX = 80;
/**
 * How long a finished reply whose text is the same as the last reply reported in this chat is held before it is reported. Seen on
 * ChatGPT (2026-12-15): for a moment the new reply shows the words of an earlier one, end marker and all, so the same call ran again and again.
 */
export const SAME_REPLY_WAIT_MS = 2500;
/**
 * The most a reply is held back (for a code box with no code in it, or a text
 * that keeps changing). After this it is reported as it is.
 */
export const EMPTY_BLOCK_WAIT_MS = 20_000;
/** How long a site may take to ask whether a reply is to be stopped. */
const STOP_ASKS_MS = 3000;
/** A wait for a quiet page that ends this much too late was cut short by a frozen page (AI Studio, 2026-12-25: 2.5 s at a time). It starts again, at most `FROZEN_TIMES` for one reply. */
export const FROZEN_MS = 1000;
const FROZEN_TIMES = 2;
/** While a reply holds a code box with no code, the page is read again this often. */
const EMPTY_BLOCK_LOOK_MS = 500;
/**
 * A card the site asks "which reply is better" on (`skipCard` of the spec) is
 * shown this long before Galamay presses Skip, so the page has finished
 * drawing it. Counted only while the tab is in front.
 */
export const SKIP_CARD_AFTER_MS = 1500;
/**
 * After Skip was pressed the card may stay this long. Until then a finished
 * reply is held (it may be the version the site then drops); after it the
 * card is the user's to answer and the reply goes on as it is.
 */
export const SKIP_CARD_GONE_MS = 5000;

function normalize(s: string): string {
  return s.replace(/\r\n/g, '\n').trim();
}

/** Text without any white space: what is compared when a page draws a sent message its own way. */
function compact(s: string): string {
  return s.replace(/\s+/g, '');
}

/** Only the letters and digits of a text, for sites that draw a sent message as markdown. */
function lettersOnly(s: string): string {
  return s.normalize('NFC').replace(/[^\p{L}\p{N}]/gu, '');
}

/** The line that opens a fenced code block: the fence and the language tag after it. */
const FENCE_OPEN = /^[ \t]*(?:`{3,}|~{3,})[^`\s]*[ \t]*\r?$/gm;

/**
 * The text for the letters rule: a fence's language tag is not one of the
 * letters. A site may draw a code box without its tag (claude.ai draws the
 * user's own box with none, ChatGPT too) or with a label of its own ("Text",
 * "Galamay"), so the tag is left out of both texts that are compared.
 */
function withoutFenceTags(s: string): string {
  return s.replace(FENCE_OPEN, '');
}

/**
 * Whether `shown` (the letters of a message as a markdown page drew it, its
 * own words such as a code box header left out) is `typed` with only some
 * letters dropped: the same first letters (up to 64, a third of the text at
 * most), the same last 12, at least half of the letters, and nothing that
 * is not in `typed`, in the same order. Markdown only ever drops letters (a
 * fence tag, a link's address, an entity's name). Too short a text is never
 * matched this way. It is the first of the two tolerant rules for a send of
 * Galamay's in progress (`ownAlike`); the second is `looksLikeSent`
 * (src/shared/own-text.ts), which also takes words added and long texts.
 */
function sameOutline(typed: string, shown: string): boolean {
  const n = Math.min(64, Math.floor(typed.length / 3));
  if (n < 12 || shown.length < typed.length / 2) return false;
  if (!shown.startsWith(typed.slice(0, n)) || !shown.endsWith(typed.slice(-12))) return false;
  let i = 0;
  for (let j = 0; j < typed.length && i < shown.length; j++) {
    if (shown.charCodeAt(i) === typed.charCodeAt(j)) i++;
  }
  return i === shown.length;
}

/** Length of a text in UTF-8 bytes. */
function utf8Bytes(s: string): number {
  return new TextEncoder().encode(s).length;
}

/** How a text put into the composer came out. `moved`: the page went on to another chat, and nothing more was touched. */
type WriteResult = 'ok' | 'not_inserted' | 'attachment' | 'moved';

/** Attributes whose changes are always watched. */
const OBSERVED = ['hidden', 'disabled', 'aria-disabled', 'class', 'style', 'data-state', 'data-stopped'];

/**
 * Text Galamay typed for one send. It stays recognisable as Galamay's own
 * from the moment it is typed until it is seen sent, by whatever route
 * (the send button, the user's Enter, a later send by the user after
 * `not_sent`), so it is never taken for a message of the user.
 */
interface OwnText {
  key: string | null;
  /** The conversation it was typed for. */
  session: string;
  text: string;
  sent: boolean;
  /** Typed, and the send button not pressed yet: it is on its way only once it has left the message box. */
  waits: boolean;
  until: number;
}

/**
 * A trusted send action of the user and what it sends: `text` is what the
 * user typed, `sent` what went to the page (with the instruction block in
 * front when `block` is set). Matched to the message that appears for it.
 */
interface Intent {
  at: number;
  /** How the send was made: the user's own Enter or click on send, or the app's `say` (for the trace only). */
  via: 'enter' | 'say';
  chatId: string | null;
  text: string;
  sent: string;
  block: string | null;
  /** Typed for a message the app sent by itself: not the user's act. */
  own?: true;
  /** Put in the message box by Galamay, and the send button not pressed yet (as in `OwnText`). */
  waits?: boolean;
  /** The page showed the message: it was sent. Being dropped from the list says nothing (another chat was opened). */
  seen?: true;
  /** A send the site has taken but not drawn yet: the intent is not dropped as old before this time. */
  keepUntil?: number;
}

/** The send of Galamay's under way (pressed, not yet seen sent): what is needed to tell that the site has taken it. */
interface SendWatch {
  /** The start of the send. */
  started: number;
  /** The chat id when the button was pressed. */
  id: string | null;
  /** The stop control showed after the press. */
  stopSeen: boolean;
  /** `send taken` was written to the trace. */
  noted: boolean;
  intent: Intent | null;
}

/** A message element, and the provider's id for it when the spec names one. */
interface MsgRef {
  el: Element;
  id: string | null;
}

/**
 * A message that was sent, as the adapter knows it: the key (`textKey`) of the
 * text sent, and that text itself when it is known (for the tolerant match).
 * The key is of what Galamay or the user sent, never of a re-read of an
 * element the page has since replaced.
 */
interface Sent {
  key: string;
  text: string | null;
  /** Pressed and not seen on the page yet: its row is still to be taken as sent (`claim`). */
  pending?: true;
}

/**
 * A chat without an id got one while the message sent in it was not found
 * on the page. Everything is kept as if it were still shown until the page
 * shows it again or `ID_JUDGEMENT_MS` have passed (see `judgePending`).
 */
interface Judging {
  since: number;
  /** What was sent: the message to look for (see `Sent`). */
  targets: Sent[];
  /** The chat's new id. */
  id: string;
  /** The delivery record moved to the new id, taken back when the chat turns out to be another one. */
  record: DeliveryRecord | null;
  /** What belongs to the chat goes with it (`onChatChanged`) also when the page showed nothing to compare. */
  carried: boolean;
  /** Messages the user sent since the id arrived: they say nothing about the chat, and are taken in once it is known. */
  later: Array<{ el: Element; intent: Intent }>;
  timer: ReturnType<typeof setInterval>;
}

/** The message of ours or the user's seen sent last, for the recheck of a reply that was missed. */
interface LastSent {
  /** The key (`textKey`) of the text sent. */
  key: string;
  /** The text sent, kept in memory for the tolerant match (it is one message). */
  text: string;
  turn: number;
  at: number;
  reported: boolean;
}

/**
 * What `setMode` answers: pressed and read back (`ok`), already the mode
 * (`already`), Galamay does nothing in this chat (`off`), no switch to press (`not_available`), not the start page of an
 * empty new chat (`not_start_page`), or, when asked for any chat, a chat that
 * is not idle (`not_ready`).
 */
export type SetModeResult = 'ok' | 'already' | 'off' | 'not_available' | 'not_start_page' | 'not_ready';

/** How long `setMode` waits for the switch to read as pressed after its press. */
export const MODE_SET_WAIT_MS = 3000;

export class ChatAdapter {
  /** The spec the provider was given, with all its designs. */
  private readonly baseSpec: ProviderSpec;
  /** The spec the page is read with now: the base, or the base with the picked design laid over it (see `refreshVariant`). */
  private design: ProviderSpec;
  private variantId: string | null = null;
  readonly gate = new InstructionGate();
  private readonly win: Window & typeof globalThis;
  private readonly doc: Document;
  private readonly hooks: AdapterHooks;
  private readonly chatRe: RegExp | null;
  private readonly pathsRe: RegExp | null;
  private stopTextRe: RegExp | null = null;
  private tempIdRe: RegExp | null = null;
  private userStripRe: RegExp | null = null;
  private captchaUrlRe: RegExp | null = null;
  private signedOutUrlRe: RegExp | null = null;
  private readonly trusted: (e: Event) => boolean;

  private observer: MutationObserver | null = null;
  private started = false;
  /** Galamay is switched on for this page (see `setActive`). */
  private on = true;
  /** What `send` answers while off: switched off, or not in use in this chat. */
  offError: string = SWITCHED_OFF;
  /** The observer and the listeners are in place: on, or switched off and finishing its own typing. */
  private attached = false;
  /** Typing of Galamay's own going on now: a `send`, or the block put in front of the user's message. */
  private typing = 0;
  /** Looks again whether the page can be let go, when only a message on its way kept it. */
  private haltTimer: ReturnType<typeof setTimeout> | null = null;
  /**
   * What the adapter saw and decided, as short lines of fixed words and
   * numbers: never a word of the page (see trace.ts). A line is added only
   * where something changes or is decided, never once per page change.
   */
  private readonly trace = new Trace();
  /** The stop control as last noted in the trace. */
  private lastStop: boolean | null = null;
  /** A reply is being written that nobody asked for here, and the trace says so once. */
  private noExpectNoted = false;
  /** Reply elements the trace has seen before (a reply drawn again is `known`). */
  private readonly repliesSeen = new WeakSet<Element>();
  /** Replies reported, with the text reported: such an element with the same text is never the reply of a later turn. */
  private readonly repliesTold = new WeakMap<Element, { turn: number; text: string }>();
  /** The user messages that were on the page when the message whose reply is awaited was: none of them is that message. */
  private olderUsers = new WeakSet<Element>();
  /** Collapses Galamay's own text in the chat into a chip (display only; see fold.ts). */
  private readonly fold: Fold | null;
  /** The user's setting: collapse Galamay's own text. */
  private collapse = true;
  /** The user's setting: press Skip on a site's "which reply is better" card (`skipCard` of the spec). */
  private skipOn = true;
  /** The card of `skipCard` shown now, and since when it has been shown with the tab in front (null while the tab is hidden). */
  private card: { el: Element; since: number | null } | null = null;
  /** Cards Skip was pressed on, and when: a card element is never pressed twice. */
  private readonly cardPressed = new WeakMap<Element, number>();
  /** Cards for which `site_card skip none` was noted. */
  private readonly cardNone = new WeakSet<Element>();
  private cardTimer: ReturnType<typeof setTimeout> | null = null;
  /** The trace noted that a finished reply is held for the card shown. */
  private cardHoldNoted = false;
  private lastState: AdapterState | null = null;
  private lastProblems = '';
  /** Whether the page shown last was one of the site's chat pages (`paths`). */
  private lastOnRoute = true;
  private lastChatId: string | null = null;
  /** User messages already seen: never new again, wherever the page puts them. */
  private readonly seenUsers = new WeakSet<Element>();
  private readonly seenIds = new Set<string>();
  /**
   * The list keys (`rowKey`) and the texts (as `textKey` reads them) of the
   * user messages seen in this conversation. A row the page draws anew (a
   * virtual list that took it out and put it back) is told from a new message
   * by these, never by how many rows the page holds or where a row sits.
   */
  private readonly seenKeys = new Set<string>();
  private readonly seenTexts = new Set<string>();
  private intents: Intent[] = [];
  /** A page file the user attached may be in the message box (see `pageFileWaiting`); one for the page. */
  private hold: PageHold<Intent> | null = null;
  private holdTimer: ReturnType<typeof setInterval> | null = null;
  private fileSaid = false;
  /** Rows that say nothing about the file: Galamay's own messages, and sends from before it was attached. */
  private readonly notNewRows = new WeakSet<Element>();
  /** When the user last pressed send, also with nothing typed (a file alone). */
  private sendPressedAt = 0;
  /** Whether the last attach handed its files to the page at all. */
  private handedOver = false;
  private sendWatch: SendWatch | null = null;
  /** Sends no longer on their way, whose message was never drawn (see `latePress`). They hold nothing up. */
  private latePressed: Intent[] = [];
  /** A `say` pressed in a background tab that the site did not take there: looked at once the tab is shown (`finishHeldSay`). */
  private heldSay: { readonly text: string; readonly intent: Intent | null; readonly sent: () => boolean; readonly on: boolean; readonly conv: Conv } | null = null;
  /** The click of the moment is Galamay's own. */
  private pressing = false;
  /** Texts of `say` sends that ended as not sent: should one go out later, it is not the user's writing. */
  private unsentSays: Array<{ key: string; until: number }> = [];
  /** Since when the chat shows as empty while a restored reply is awaited (see `dropEmptyRestore`). */
  private emptySince: number | null = null;
  private emptyTimer: ReturnType<typeof setTimeout> | null = null;
  private ownTexts: OwnText[] = [];
  /**
   * User message elements that appeared during the send under way (`send` or
   * `say`) and that the adapter could not take as its own or the user's; null
   * while no send is under way.
   */
  private unmatched: Set<Element> | null = null;
  /**
   * The last send of Galamay's ended as not sent although the page showed a
   * new user message that matched nothing: the site draws its messages in a
   * way the adapter does not know (what a changed site looks like). Cleared
   * when a send is seen. Stays inside the page: the probe (`probe`) reads it.
   */
  private unconfirmedSend = false;
  /**
   * A message was taken as sent (a send of Galamay's, the user's, or the one
   * an id judgement looked for) only by a tolerant rule, not by the normal
   * one: the site draws the user's text another way than the spec reads it.
   * Stays set until the page is loaded again. Page only: the probe reads it
   * (`probe`), it is not on the wire and `probeOk` does not change for it.
   */
  private looseMatch = false;
  /** New user messages that matched nothing yet while a send was on its way (see `watchLate`). */
  private late: Array<{ el: Element; at: number; key: string; cut: boolean }> = [];
  /**
   * The reply awaited. `live` is true when this page saw the message that
   * asked for it; false when it was restored after a reload, in which case
   * only a reply seen in progress counts (see `current.watched`). `ask` is
   * that message, when this page saw it. `sent` is the text sent for it, when
   * known: what is looked for when the page draws the message again.
   */
  private expect: { turn: number; live: boolean; ask: MsgRef | null; again: boolean; sent: string | null } | null = null;
  /** Conversation key -> the last reply reported in it: a reply written again with the same text is not news. */
  private readonly lastReply = new Map<string, { turn: number; text: string }>();
  /** Messages this page saw ask for a reply, with their turns (newest last, bounded). */
  private asks: Array<{ key: string; turn: number; ask: MsgRef; compact: string }> = [];
  private readonly reported = new Map<string, number>();
  /** Conversation key -> highest turn used in it: a new turn is always above it. */
  private readonly floors = new Map<string, number>();
  private prompts: readonly SavedPrompt[] = [];
  /** The message that carried the instruction block in a chat without an id yet. */
  private newChatMsg: (MsgRef & { compact: string; sent: string }) | null = null;
  /**
   * The reply being followed. `watched` starts true for a live expectation
   * and turns true once the reply is seen in progress (the stop button, or
   * the reply without its finished marker). A reply for a restored
   * expectation that is first seen already finished was on the page before
   * this page load, and is not reported. `reply` is the element followed.
   */
  private current: {
    turn: number;
    text: string;
    sawGenerating: boolean;
    watched: boolean;
    reply: MsgRef | null;
    /** Trace only: the reply element was noted, with this id (a short one), and the finished marker was noted. */
    traced: boolean;
    idSeen: string | null;
    markerNoted: boolean;
    /** When the report was first held back (null: never); for `reportable`. */
    heldAt: number | null;
    /** The page looked finished (nothing written now) on an earlier look; false while it writes. */
    finishedSeen: boolean;
    /** When the text last changed after the page looked finished (null: it did not); only such a change holds the report. */
    lateChangeAt: number | null;
    /** How often the wait for a quiet page began again because the page had been frozen. */
    frozen: number;
  } | null = null;
  /** An id that arrived for a new chat whose sent message was not found yet; null when no judgement is open. */
  private judging: Judging | null = null;
  /**
   * The last message of ours or the user's seen sent in this conversation,
   * for the recheck. Cleared only by a real change of conversation (a reset,
   * switching off, a restore by the background), never by a judgement still open.
   */
  private lastSent: LastSent | null = null;
  private recheckTimer: ReturnType<typeof setInterval> | null = null;
  /** The reply the last recheck found finished, to see it unchanged on the next one. */
  private recheckSeen: { el: Element; text: string } | null = null;
  /** A missing part of the page: when it was first missed, and which are reported now (see `problems`). */
  private readonly problemSince = new Map<PageProblem, number>();
  private readonly problemHeld = new Set<PageProblem>();
  private problemTimer: ReturnType<typeof setTimeout> | null = null;
  /** Random token for this page load and conversation; renewed when a new chat starts. */
  private sessionToken = newSession();
  private stoppedByUs = false;
  private stalled = false;
  private stallTimer: ReturnType<typeof setTimeout> | null = null;
  /**
   * A rule that judges the page by what it draws was set aside while the tab
   * was in the background (the stall rule, a send not seen sent, a missing
   * part of the page): sites stop drawing in a tab nobody looks at. Cleared
   * when the tab is shown again.
   */
  private setAsideHidden = false;
  private shownTimer: ReturnType<typeof setTimeout> | null = null;
  /** When the tab was last shown after a time hidden (0: not since the start). */
  private shownAt = 0;
  private settleTimer: ReturnType<typeof setTimeout> | null = null;
  private settleDue = false;
  private sendChain: Promise<unknown> = Promise.resolve();
  private readonly waiters = new Set<{ check: () => void; cancel: () => void }>();

  constructor(spec: ProviderSpec, win: Window & typeof globalThis, hooks: AdapterHooks = {}, opts: AdapterOptions = {}) {
    this.trusted = opts.isTrusted ?? ((e) => e.isTrusted);
    this.attachTimes = opts.attachTimes ?? ATTACH_TIMES;
    this.baseSpec = spec;
    this.design = spec;
    this.win = win;
    this.doc = win.document;
    this.hooks = hooks;
    // The address rules never change with the design.
    this.chatRe = specRegExp(spec.chatIdPattern);
    this.pathsRe = specRegExp(spec.paths);
    this.loadSpec(spec);
    // The chip reads a message exactly as everything else here does.
    this.fold = spec.fold || spec.variants?.some((v) => v.spec.fold !== undefined)
      ? new Fold(
          win,
          spec,
          {
            text: (el) => this.userTextOf(el),
            // A line of a message the site draws as markdown is read as markdown too, so the lines add up to the message's text.
            line: (el) => (this.spec.userText?.markdown === true ? this.markdownLine(el) : toPlainText(el, this.spec.userText?.ignore)),
            cut: (el) => this.isCut(el),
            cutOwn: (shown, sent) => this.cutOwn(shown, sent),
            code: (box) => readCodeBox(box, this.spec.codeBlock),
            busy: (el) => this.replyBusy(el),
            root: () => this.scope(),
          },
          { markUrls: opts.markUrls, note: (text) => this.trace.add(text) },
        )
      : null;
  }

  /** The spec the page is read with now: the design picked for it (`refreshVariant`), else the provider's own. */
  get spec(): ProviderSpec {
    return this.design;
  }

  /** The words and expressions that come from the spec and are made once. */
  private loadSpec(spec: ProviderSpec): void {
    this.stopTextRe = specRegExp(spec.stopText);
    this.tempIdRe = specRegExp(spec.messageIdTemporary);
    this.userStripRe = specRegExp(spec.userText?.strip);
    this.captchaUrlRe = specRegExp(spec.states.captchaUrl);
    this.signedOutUrlRe = specRegExp(spec.states.signedOutUrl);
  }

  /**
   * Picks the design of the page (`variants` of the spec): the first whose
   * `when` matches an element that is shown, else the provider's base spec.
   * Looked at on start, when the chat changes, and after every change of the
   * page. A reply being awaited or text being typed keeps the design it began
   * with (`force` overrides that, for a chat that changed). A change is
   * written to the trace as `variant <id>`, and what was seen is history in
   * the new design's terms.
   */
  private refreshVariant(force = false): void {
    const variants = this.baseSpec.variants;
    if (variants === undefined || variants.length === 0) return;
    if (!force && (this.expect !== null || this.typing > 0)) return;
    let found: SpecVariant | null = null;
    for (const v of variants) {
      if (this.anywhere(v.when).some((el) => this.visible(el))) {
        found = v;
        break;
      }
    }
    const id = found === null ? null : found.id;
    if (id === this.variantId) return;
    this.variantId = id;
    this.design = specForVariant(this.baseSpec, found);
    this.loadSpec(this.design);
    this.fold?.setSpec(this.design);
    this.trace.add(`variant ${id ?? 'base'}`);
    // The new design names the messages another way: what it shows now is history, not new.
    this.markAllSeen();
  }

  /** Whether `el` is, or is inside, an element that matches `sel`. */
  private matchesAbove(el: Element, sel: string): boolean {
    try {
      return el.closest(sel) !== null;
    } catch {
      return false;
    }
  }

  /**
   * Presses `el` for Galamay. The one place that presses anything, so that
   * what the spec says is never pressed (`neverPress`: the site's own
   * permission card) is never pressed, whoever asks.
   */
  private press(el: HTMLElement): boolean {
    const never = this.spec.neverPress;
    if (never !== undefined) {
      if (this.matchesAbove(el, never)) {
        this.trace.add('press refused why=never_press');
        return false;
      }
    }
    this.pressing = true;
    try {
      el.click();
    } finally {
      this.pressing = false;
    }
    return true;
  }

  // ---- the site's "which reply is better" card -------------------------------

  /** The card of the spec's `skipCard` while it is shown, on a chat page of the site. */
  private shownCard(): Element | null {
    const rule = this.spec.skipCard;
    if (rule === undefined || !this.onRoute()) return null;
    return this.all(rule.card).find((el) => this.visible(el)) ?? null;
  }

  /** The controls in `card` that are enabled and whose own trimmed text is the spec's word in full (`skipCard.text`). */
  private skipButtons(card: Element): HTMLElement[] {
    const rule = this.spec.skipCard;
    const re = specRegExp(rule?.text, 'i');
    if (rule === undefined || re === null) return [];
    let found: Element[];
    try {
      found = Array.from(card.querySelectorAll(rule.button));
    } catch {
      return [];
    }
    return found.filter((b): b is HTMLElement => this.enabled(b) && re.test(b.textContent.trim()));
  }

  /**
   * Galamay presses Skip on the card (the spec's `skipCard`) when it is on and
   * in use in this tab and the user's setting is on. Looked at on every change
   * of the page and by a timer. After the card has been shown for
   * `SKIP_CARD_AFTER_MS` (with the tab in front: a hidden tab waits until it is
   * shown, and counts from then) the one enabled control with the spec's word
   * is pressed, once per card element. No such control, or more than one: the
   * card is left to the user.
   */
  private watchCard(): void {
    this.clearCardTimer();
    const card = this.on && this.skipOn ? this.shownCard() : null;
    if (card === null) {
      this.card = null;
      this.cardHoldNoted = false;
      return;
    }
    if (this.card?.el !== card) {
      this.card = { el: card, since: null };
      this.cardHoldNoted = false;
      this.trace.add('site_card shown');
    }
    const c = this.card;
    if (this.isHidden()) {
      c.since = null;
      return;
    }
    const now = Date.now();
    c.since ??= now;
    const pressedAt = this.cardPressed.get(card);
    if (pressedAt !== undefined) {
      // Pressed: the card has this long to go; then the user answers it.
      this.armCard(SKIP_CARD_GONE_MS - (now - pressedAt));
      return;
    }
    const wait = SKIP_CARD_AFTER_MS - (now - c.since);
    if (wait > 0) {
      this.armCard(wait);
      return;
    }
    if (!this.pressSkip(card)) {
      if (!this.cardNone.has(card)) {
        this.cardNone.add(card);
        this.trace.add('site_card skip none');
      }
      return;
    }
    this.cardPressed.set(card, now);
    this.trace.add('site_card skip pressed');
    this.armCard(SKIP_CARD_GONE_MS);
  }

  /**
   * The one press that is not `press`: it presses the control `skipButtons` finds
   * in the card of `skipCard`, and nothing else; `neverPress` still bars every other press in
   * the card. The control must be the only match, else nothing is pressed and the answer is false.
   */
  private pressSkip(card: Element): boolean {
    const [only, ...others] = this.skipButtons(card);
    if (only === undefined || others.length > 0) return false;
    only.click();
    return true;
  }

  /**
   * Whether Skip is still to be pressed on the card shown, or was pressed and the card has
   * not been gone for long: the finished reply is held meanwhile, as the site may drop
   * the version Galamay read. Not when there is no control to press (after
   * `SKIP_CARD_AFTER_MS`), when the setting is off, or `SKIP_CARD_GONE_MS` after the press.
   */
  private skipPending(): boolean {
    const c = this.card;
    if (c === null || !this.on || !this.skipOn || !this.visible(c.el)) return false;
    const now = Date.now();
    const pressedAt = this.cardPressed.get(c.el);
    if (pressedAt !== undefined) return now - pressedAt < SKIP_CARD_GONE_MS;
    return this.skipButtons(c.el).length === 1 || (c.since !== null && now - c.since < SKIP_CARD_AFTER_MS);
  }

  private armCard(ms: number): void {
    if (ms <= 0) return;
    this.cardTimer = setTimeout(() => {
      this.cardTimer = null;
      this.evaluate();
    }, ms);
  }

  private clearCardTimer(): void {
    if (this.cardTimer !== null) clearTimeout(this.cardTimer);
    this.cardTimer = null;
  }

  private clearCard(): void {
    this.clearCardTimer();
    this.card = null;
    this.cardHoldNoted = false;
  }

  // ---- lifecycle ---------------------------------------------------------

  start(): void {
    if (this.started) return;
    this.started = true;
    this.refreshVariant(true);
    this.lastChatId = this.chatId();
    this.lastOnRoute = this.onRoute();
    this.trace.add(`start provider=${this.spec.id} path=${this.pathWord()} id=${shortId(this.lastChatId)}`);
    this.trace.add(`tab ${this.isHidden() ? 'hidden' : 'shown'} at=start`);
    this.doc.addEventListener('visibilitychange', this.onVisibility);
    if (this.on) this.attach();
  }

  dispose(): void {
    if (this.holdTimer !== null) clearInterval(this.holdTimer);
    this.holdTimer = null;
    this.doc.removeEventListener('visibilitychange', this.onVisibility);
    this.clearShown();
    this.detach();
    this.endJudging();
    this.clearProblemTimer();
    if (this.emptyTimer !== null) clearTimeout(this.emptyTimer);
    this.emptyTimer = null;
    this.clearStall();
    this.clearSettle();
    this.clearHalt();
    for (const w of [...this.waiters]) w.cancel();
    this.started = false;
  }

  /** Whether the tab of this page is not the one in front (the browser's own word for it). */
  isHidden(): boolean {
    return this.doc.visibilityState === 'hidden';
  }

  /**
   * The tab goes to the background or comes to the front. Sites stop drawing
   * in a background tab (a sent message, a reply), and go on when the tab is
   * shown, so while it is hidden nothing is judged from what the page draws
   * (see `setAside`). When it is shown again: the stall is cleared and its
   * wait starts anew, the page is read at once for a reply drawn meanwhile
   * (the recheck, not at its timer), and the state is judged again.
   */
  private readonly onVisibility = (): void => {
    if (this.isHidden()) {
      this.trace.add('tab hidden');
      // The note for the side panel follows at once.
      if (this.attached) this.evaluate();
      return;
    }
    this.trace.add(`tab shown aside=${this.setAsideHidden}`);
    this.setAsideHidden = false;
    this.stalled = false;
    this.shownAt = Date.now();
    // The quiet time counts from now where the site drew nothing meanwhile (see `undrawn`).
    if (this.spec.drawsOnlyShown === true) this.clearSettle();
    for (const i of this.intents) if (i.keepUntil === Number.POSITIVE_INFINITY) i.keepUntil = Date.now() + SEND_TAKEN_KEEP_MS;
    void this.finishHeldSay();
    if (!this.attached) return;
    if (this.expect !== null) this.armStall();
    // Now, not at the timer: a reading from before (while hidden) that is the same now counts as the first of the two.
    this.recheck();
    this.clearShown();
    // A second reading soon after: the recheck takes a reply only when two readings agree.
    this.shownTimer = setTimeout(() => {
      this.shownTimer = null;
      this.recheck();
      this.evaluate();
    }, SHOWN_RECHECK_MS);
    this.evaluate();
  };

  /** Whether a reply that looks finished may be only partly drawn: the site draws in a shown tab only, and this one is hidden or was shown a moment ago. */
  private undrawn(): boolean {
    if (this.spec.drawsOnlyShown !== true) return false;
    return this.isHidden() || Date.now() - this.shownAt < this.spec.settleMs;
  }

  private clearShown(): void {
    if (this.shownTimer !== null) clearTimeout(this.shownTimer);
    this.shownTimer = null;
  }

  /** A rule that judges the page by what it draws is set aside because the tab is in the background; noted once per time away. */
  private setAside(rule: string): void {
    if (!this.setAsideHidden) this.trace.add(`aside ${rule} why=tab_hidden`);
    this.setAsideHidden = true;
  }

  /** Whether Galamay is switched on for this page. */
  get active(): boolean {
    return this.on;
  }

  /**
   * The user's setting for collapsing Galamay's own text in the chat (the
   * instruction block and results messages) into a chip. Applied at once;
   * while Galamay is off nothing is collapsed.
   */
  setCollapse(on: boolean): void {
    this.collapse = on;
    this.syncFold();
  }

  /** The language changed: what Galamay drew among the messages is written again. */
  redraw(): void {
    this.fold?.redraw();
  }

  /**
   * The user's setting for pressing Skip on a site's "which reply is better"
   * card (the spec's `skipCard`). Applied at once.
   */
  setSkipCard(on: boolean): void {
    if (on === this.skipOn) return;
    this.skipOn = on;
    this.evaluate();
  }

  private syncFold(): void {
    this.fold?.setEnabled(this.started && this.attached && this.on && this.collapse);
  }

  /**
   * Switches Galamay on or off for this page.
   *
   * Off: the user's Enter, Ctrl+Enter and send button are the site's own
   * again at once, and `send`, `stop` and `newChat` do nothing (`send`
   * answers `SWITCHED_OFF`). Text Galamay is typing right now (its own message,
   * or the instruction block in front of the user's message) is finished
   * and its message seen sent first, so nothing half-typed stays in the
   * composer; then the observer and the listeners go, and the reply awaited
   * is forgotten: nothing more is read or reported.
   *
   * On again: everything the page shows now is history, read as on a page
   * load. A chat that never got the instruction block gets it in front of
   * the next message the user sends there, once, whether it is new or was
   * under way while Galamay was off; a chat that got it keeps it.
   */
  setActive(on: boolean): void {
    if (on === this.on) return;
    this.on = on;
    if (!this.started) return;
    if (!on) {
      this.syncFold();
      this.maybeHalt();
      return;
    }
    this.clearHalt();
    if (this.attached) return; // still finishing its own typing: it simply goes on
    this.catchUp();
    this.attach();
  }

  private attach(): void {
    this.attached = true;
    this.lastOnRoute = this.onRoute();
    this.markAllSeen();
    // Capture phase on the window: runs before the page's own handlers on
    // the composer and the send button.
    this.win.addEventListener('keydown', this.onKeyDown, true);
    this.win.addEventListener('click', this.onClick, true);
    this.win.addEventListener('popstate', this.onNavigate);
    this.win.addEventListener('hashchange', this.onNavigate);
    this.observer = new this.win.MutationObserver(() => this.evaluate());
    this.observer.observe(this.doc.documentElement, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
      attributeFilter: [...new Set([...OBSERVED, ...(this.spec.observe ?? [])])],
    });
    this.evaluate();
    this.syncFold();
    // A reply that finished and was missed is looked for now and then (see `recheck`).
    this.recheckTimer = setInterval(() => this.recheck(), RECHECK_MS);
  }

  private detach(): void {
    if (this.recheckTimer !== null) clearInterval(this.recheckTimer);
    this.recheckTimer = null;
    this.recheckSeen = null;
    this.observer?.disconnect();
    this.observer = null;
    this.win.removeEventListener('keydown', this.onKeyDown, true);
    this.win.removeEventListener('click', this.onClick, true);
    this.win.removeEventListener('popstate', this.onNavigate);
    this.win.removeEventListener('hashchange', this.onNavigate);
    this.attached = false;
    this.clearCard();
    this.syncFold();
  }

  /**
   * Switched off: lets the page go once nothing of Galamay's is being typed
   * and no message carrying the block is still on its way to the page (at
   * most `USER_INTENT_MS`).
   */
  private maybeHalt(): void {
    if (this.on || !this.attached || this.typing > 0) return;
    this.pruneIntents(Date.now());
    if (this.intents.some((i) => i.block !== null)) {
      if (this.haltTimer === null) {
        this.haltTimer = setTimeout(() => {
          this.haltTimer = null;
          this.maybeHalt();
        }, USER_INTENT_MS + 100);
      }
      return;
    }
    this.halt();
  }

  private halt(): void {
    this.detach();
    this.clearHalt();
    this.clearStall();
    this.clearSettle();
    for (const w of [...this.waiters]) w.cancel();
    // Nothing more is read: the reply awaited is not reported, and no message is matched any more.
    this.noteCleared('switched_off', 'switched_off');
    this.expect = null;
    this.current = null;
    if (this.judging !== null) {
      // Nothing will tell any more whether this is the same chat, so it is taken for another one.
      this.takeBack(this.judging);
      this.endJudging();
      this.sessionToken = newSession();
    }
    this.lastSent = null;
    this.stalled = false;
    this.intents = [];
    this.latePressed = [];
    this.late = [];
    // The state without the reply awaited, so the app does not hold a message for a page that is off.
    const off = this.state();
    if (off !== this.lastState) this.trace.add(`state ${String(this.lastState)}->${off}`);
    this.lastState = off;
    this.lastProblems = [...this.problems(), ...this.notes()].join(',');
    this.hooks.onState?.(this.lastState);
  }

  private clearHalt(): void {
    if (this.haltTimer !== null) clearTimeout(this.haltTimer);
    this.haltTimer = null;
  }

  /** Switched on again: what changed on the page while Galamay was off, as far as it can tell. */
  private catchUp(): void {
    const chat = this.chatId();
    if (chat !== this.lastChatId) {
      this.chatSwitched(this.lastChatId, chat);
      return;
    }
    // Without a chat id: the conversation that got the block is gone from the page, so this is another one.
    if (chat === null && this.newChatMsg !== null && this.findAgain(this.newChatMsg, this.spec.userMessage, this.newChatMsg.compact) === null) {
      this.gate.newChat();
      this.newConversation();
    }
  }

  /** State the background remembers for this tab (after a reload or a worker restart). */
  restore(init: {
    instructions: string | null;
    delivered: Record<string, string>;
    expect: { key: string; turn: number } | null;
    reported: Record<string, number>;
    turns?: Record<string, number>;
  }): void {
    this.gate.restore(init.delivered);
    if (init.instructions !== null && this.gate.heldText === null) this.gate.hold(init.instructions);
    for (const [chat, turn] of Object.entries(init.reported)) {
      if ((this.reported.get(chat) ?? 0) < turn) this.reported.set(chat, turn);
    }
    this.turnsUsed(init.turns ?? {});
    // Switched off, no reply is awaited: nothing is read.
    if (!this.on) return;
    const key = chatKey(this.conv());
    // A reply the page was writing when this page loaded is the one the background still waits for.
    if (this.expect?.again === true && init.expect !== null && init.expect.key === key) {
      this.noteCleared('restored', 'restored');
      this.expect = null;
      this.current = null;
      this.lastSent = null;
    }
    if (this.expect === null && init.expect !== null && init.expect.key === key) {
      if ((this.reported.get(key) ?? 0) < init.expect.turn) {
        this.expect = { turn: init.expect.turn, live: false, ask: null, again: false, sent: null };
        this.trace.add(`expect set turn=${init.expect.turn} by=restore`);
        this.armStall();
      }
    }
    this.evaluate();
  }

  /** The highest turns already used in conversations (kept by the background across reloads and restarts). */
  turnsUsed(turns: Record<string, number>): void {
    for (const [chat, turn] of Object.entries(turns)) {
      if (Number.isSafeInteger(turn) && turn > (this.floors.get(chat) ?? 0)) this.floors.set(chat, turn);
    }
  }

  /**
   * The user asked for the instructions again: they go in front of the next
   * message in the chat shown. Returns that chat's id, for the background to
   * forget its record too (null for a chat without an id yet).
   */
  instructionsAgain(): string | null {
    const chat = this.chatId();
    this.gate.forget(chat);
    return chat;
  }

  /** The user's saved prompts, for `/name` at the start of a message they send. */
  setPrompts(list: readonly SavedPrompt[]): void {
    this.prompts = list;
  }

  /**
   * Puts a saved prompt into the message box because the user asked for it
   * in the side panel; what they had typed there becomes its input. Nothing
   * is sent. False when the box does not take it (it is then as it was).
   */
  async insertPrompt(prompt: SavedPrompt): Promise<boolean> {
    if (!this.started || this.typing > 0 || !this.onRoute()) return false;
    // Looked at first: once another chat shows, or may show, what is in the box is not touched.
    this.evaluate();
    if (this.judging !== null) return false;
    const composer = this.one(this.spec.composer.selector);
    if (!composer) return false;
    const typed = this.readComposer(composer);
    // Galamay's own text waiting there is not the user's.
    if (this.ownText(typed) !== null) return false;
    this.typing++;
    this.sayChat = this.chatId();
    try {
      return (await this.writeComposer(composer, fillPrompt(prompt, typed))) === 'ok';
    } finally {
      this.typing--;
      this.maybeHalt();
    }
  }

  /**
   * Puts files the user chose ("Attach a page") into the message box and
   * nothing more: nothing is typed or sent. Null when they are in, else why
   * not. Text the user has in the box is left as it is.
   */
  async attachForUser(files: readonly File[]): Promise<string | null> {
    if (!this.started || !this.onRoute()) return ATTACH_WORDS.page;
    const composer = this.one(this.spec.composer.selector);
    if (!composer) return ATTACH_WORDS.page;
    if (this.typing > 0) return ATTACH_WORDS.typing;
    if (this.generating() || this.expect !== null) return ATTACH_WORDS.replying;
    // Galamay's own text, typed and not sent yet, would take the file with it.
    if (this.ownText(this.readComposer(composer)) !== null) return ATTACH_WORDS.waiting;
    // A way that fails takes what it added out again: never with the user's own files there.
    if (this.filesShown() > 0 || this.attachmentCount() > 0) return ATTACH_WORDS.held;
    this.typing++;
    // Held from before the site gets the file, whatever comes of it: many sites cannot show that it is there.
    const earlier = this.hold;
    const hold = this.startHold();
    try {
      const session = this.sessionToken;
      this.sayChat = this.chatId();
      const failed = await this.attachFiles(composer, files, session);
      // Told in words: this answer is shown to the user.
      if (failed !== null && !this.stays(session)) return ATTACH_WORDS.page;
      if (failed !== null && this.hold === hold && this.nothingAdded()) {
        this.hold = earlier;
        if (earlier === null) this.endHold();
      }
      return failed;
    } finally {
      this.attachedRemove = null;
      this.typing--;
      this.maybeHalt();
    }
  }

  /**
   * A page file the user attached may still be in the message box: Galamay
   * sends nothing of its own, in whatever chat the page shows. It ends when a
   * new message of the user is seen on the page (not one the app sent by
   * itself), when the user says the file is gone, with a new page, or when
   * the attach surely added nothing (src/content/page-hold.ts).
   */
  pageFileWaiting(): boolean {
    this.lookAtHold();
    return this.hold !== null;
  }

  /** "The file is gone", from the user in the side panel. */
  pageFileGone(): void {
    this.endHold();
  }

  private startHold(): PageHold<Intent> {
    const before = new Set(this.intents);
    const hold = new PageHold<Intent>(
      {
        chat: () => this.chatId(),
        readable: () => this.onRoute(),
        rows: () => this.all(this.spec.userMessage).map((el) => ({ el, id: this.msgId(el), key: this.rowKey(el), text: this.textKey(this.userTextOf(el)) })),
        notNew: (el) => this.saysNothing(el, before),
        emptyChat: () => this.emptyChatShown(),
        busy: () => this.generating(),
        atEnd: (last) => this.newestShown(last),
      },
      before,
    );
    this.hold = hold;
    this.holdTimer ??= setInterval(() => this.lookAtHold(), HOLD_LOOK_MS);
    this.sayPageFile();
    return hold;
  }

  private lookAtHold(): void {
    if (this.hold?.check() === true) this.endHold();
  }

  private endHold(): void {
    this.hold = null;
    if (this.holdTimer !== null) clearInterval(this.holdTimer);
    this.holdTimer = null;
    this.sayPageFile();
  }

  private sayPageFile(): void {
    const waiting = this.hold !== null;
    if (waiting === this.fileSaid) return;
    this.fileSaid = waiting;
    this.hooks.onPageFile?.(waiting);
  }

  /** The attach that just failed added nothing for certain: nothing was handed over, or the site shows its files and shows none. */
  private nothingAdded(): boolean {
    const a = this.spec.attach;
    return !this.handedOver || (typeof a !== 'string' && a.verified && this.filesShown() === 0 && this.attachmentCount() === 0);
  }

  /** `before`: the sends already under way when the file was attached. */
  private saysNothing(el: Element, before: ReadonlySet<Intent>): boolean {
    if (this.notNewRows.has(el)) return true;
    const text = this.userTextOf(el);
    // Sent before the file was attached, and only drawn now.
    if ([...before].some((i) => (text === '' ? this.intents.includes(i) : this.sentBy(i, text, this.isCut(el)) !== null))) return true;
    // Galamay's own messages start with its marker; one with the instruction block in front is the user's.
    if (/^\s*\[galamay(?! instructions\])/i.test(text)) return true;
    if (isAutomatic(text)) return true;
    // Not filled in yet while a text of Galamay's is on its way: it may be that one.
    if (text === '') return this.ownTexts.some((o) => !o.sent && o.until >= Date.now());
    return this.ownDrawn(text, this.isCut(el)) !== null;
  }

  /** The list of messages is at its newest end: what it shows then is all that is new. */
  private newestShown(last: Element): boolean {
    for (let e = last.parentElement; e !== null; e = e.parentElement) {
      if (e.scrollHeight - e.clientHeight <= AT_END_PX) continue;
      const style = this.win.getComputedStyle(e);
      if (style.overflowY !== 'auto' && style.overflowY !== 'scroll' && e !== this.doc.scrollingElement) continue;
      // A list that runs from the bottom up counts its scroll below zero.
      if (style.flexDirection === 'column-reverse') return e.scrollTop >= -AT_END_PX;
      return e.scrollHeight - e.scrollTop - e.clientHeight <= AT_END_PX;
    }
    return true;
  }

  holdInstructions(text: string): boolean {
    return this.gate.hold(text);
  }

  // ---- queries -------------------------------------------------------------

  /** The conversation this page shows now. */
  conv(): Conv {
    return { chatId: this.chatId(), session: this.sessionToken };
  }

  /**
   * The conversation as it is told outside this page. An id that is still
   * being judged (`judgePending`) is not told: it may be that of another chat,
   * and whoever hears of it ties it to this conversation for good.
   */
  told(): Conv {
    return this.judging !== null ? { chatId: null, session: this.sessionToken } : this.conv();
  }

  /** The trace so far, oldest first: fixed words and numbers only, never page content (see trace.ts). */
  traceList(): TraceEntry[] {
    return this.trace.list();
  }

  /**
   * Adds a line to the trace for the content script around the adapter (what
   * it holds back or drops). Fixed words and numbers only, as the trace takes
   * nothing else (see trace.ts); it cleans what it is given all the same.
   */
  note(text: string): void {
    this.trace.add(text);
  }

  /** Where the address points, as a word: not a chat page of the site, a new chat (no id yet), or a chat. */
  private pathWord(): 'new' | 'chat' | 'off' {
    if (!this.onRoute()) return 'off';
    return this.chatId() === null ? 'new' : 'chat';
  }

  chatId(): string | null {
    if (!this.chatRe) return null;
    const loc = this.win.location;
    const m = this.chatRe.exec(`${loc.pathname}${loc.search}${loc.hash}`);
    const id = m?.[1];
    return id && id.length <= 256 ? id : null;
  }

  /** Whether the page shown is one of the site's chat pages (the spec's `paths`). */
  onRoute(): boolean {
    return this.pathsRe === null || this.pathsRe.test(this.win.location.pathname);
  }

  state(): AdapterState {
    if (!this.onRoute()) return 'error';
    const s = this.spec.states;
    const loc = `${this.win.location.pathname}${this.win.location.search}`;
    if (this.captchaUrlRe?.test(loc) || (s.captcha && this.all(s.captcha).some((el) => this.visible(el)))) return 'captcha';
    if (this.signedOutUrlRe?.test(loc) || (s.signedOut && this.visible(this.one(s.signedOut))) || this.signedOutNotice()) return 'signed_out';
    if ((s.messageCap && this.visible(this.one(s.messageCap), true)) || this.capNotice() !== null) return 'message_cap';
    if (this.stalled || (s.needsUser && this.visible(this.one(s.needsUser)))) return 'needs_user';
    if (s.error && this.visible(this.one(s.error))) return 'error';
    // Health check: without the parts it works with, the adapter cannot work.
    if (this.problems().length > 0) return 'error';
    if (this.generating() || this.expect !== null) return 'busy';
    return 'ready';
  }

  /**
   * How the site's message limit is tried again after a speed limit (`states.messageCapText.retry`): the first wait in
   * ms (doubled with each try) and the most tries, and whether to type again while the notice is still shown; null when the spec says the limit is no short one (a quota).
   */
  capRetry(): { afterMs: number; times: number; whileShown: boolean } | null {
    const r = this.spec.states.messageCapText?.retry;
    if (r === undefined) return null;
    const afterMs = Math.min(600_000, Math.max(1000, Math.round(r.afterMs ?? 20_000)));
    const times = Math.min(5, Math.max(1, Math.round(r.times ?? 3)));
    return { afterMs, times, whileShown: r.whileShown === true };
  }

  /**
   * What the page shows, for a send again after a speed limit: `cap` (the limit notice is shown), `clear` (it is
   * not, and nothing else keeps a message back) or `other` (a bot check, a sign-in, a question of the site, an error,
   * or a reply being written: not the speed limit, so nothing is sent again).
   */
  capSituation(): 'cap' | 'clear' | 'other' {
    if (!this.onRoute()) return 'other';
    const s = this.spec.states;
    const loc = `${this.win.location.pathname}${this.win.location.search}`;
    if (this.captchaUrlRe?.test(loc) || (s.captcha && this.all(s.captcha).some((el) => this.visible(el)))) return 'other';
    if (this.signedOutUrlRe?.test(loc) || (s.signedOut && this.visible(this.one(s.signedOut))) || this.signedOutNotice()) return 'other';
    if ((s.messageCap && this.visible(this.one(s.messageCap), true)) || this.capNotice() !== null) return 'cap';
    if ((s.needsUser && this.visible(this.one(s.needsUser))) || (s.error && this.visible(this.one(s.error)))) return 'other';
    if (this.stopEl() !== null) return 'other';
    return 'clear';
  }

  /**
   * What the site shows where the status chip may sit, for the chip to stay off it: the notice behind the state now
   * (its message limit, or its question to the user), else the control the spec names (`chipBelow`); null when there
   * is none. It is only looked at.
   */
  underChip(): Element | null {
    if (!this.onRoute()) return null;
    const s = this.spec.states;
    const shown = (sel: string | undefined, faded = false): Element | null => {
      const el = sel ? this.one(sel) : null;
      return el !== null && this.visible(el, faded) ? el : null;
    };
    const el = shown(s.messageCap, true) ?? this.capNotice() ?? shown(s.needsUser);
    // The whole box of the notice, where the site marks it.
    if (el !== null) return el.closest('[role="alert"], [role="status"], [role="dialog"], [role="alertdialog"]') ?? el;
    return shown(this.spec.chipBelow);
  }

  /** Whether the site's own retry control (`retry.control`) is shown and enabled. It is only read, never pressed. */
  capRetryOffered(): boolean {
    const sel = this.spec.states.messageCapText?.retry?.control;
    return sel !== undefined && this.enabled(this.one(sel));
  }

  /** A sign-in box told by its words (`states.signedOutText`). */
  private signedOutNotice(): boolean {
    const rule = this.spec.states.signedOutText;
    if (rule === undefined || !this.onRoute()) return false;
    const re = specRegExp(rule.pattern, 'i');
    return re !== null && this.all(rule.selector).some((el) => re.test(el.textContent) && !this.inMessage(el) && this.visible(el));
  }

  /** The message limit notice, told by its words (`states.messageCapText`); never one inside a message of the chat. */
  private capNotice(): Element | null {
    const rule = this.spec.states.messageCapText;
    if (rule === undefined || !this.onRoute()) return null;
    const re = specRegExp(rule.pattern, 'i');
    if (re === null) return null;
    for (const el of this.all(rule.selector)) {
      const text = el.textContent.trim();
      // A notice is a short line; a long element is not one.
      if (text.length > 300 || !re.test(text)) continue;
      if ((rule.inRow === true ? this.inMessageText(el) : this.inMessage(el)) || !this.visible(el, true)) continue;
      // A notice in a row counts only in the last row: an older one stays on the page after the chat has gone on.
      if (rule.inRow === true && !this.inLastRow(el)) continue;
      return el;
    }
    return null;
  }

  /**
   * Whether `el` is inside the words of a user or assistant message: the text the spec reads, not the whole row. A
   * site may put its notice in the row of the message it refused, under the bubble (seen on DeepSeek, 2026-12-15).
   */
  private inMessageText(el: Element): boolean {
    const user = this.spec.userText?.selector ?? this.spec.userMessage;
    const reply = this.spec.assistantContent ?? this.spec.assistantMessage;
    try {
      return el.closest(user) !== null || el.closest(reply) !== null;
    } catch {
      return this.inMessage(el);
    }
  }

  /** Whether no message of the chat comes after `el`: it is in the last message, or after it. */
  private inLastRow(el: Element): boolean {
    const rows = this.all(`${this.spec.userMessage}, ${this.spec.assistantMessage}`);
    const last = rows[rows.length - 1];
    if (last === undefined) return true;
    return last.contains(el) || (last.compareDocumentPosition(el) & this.win.Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
  }

  /** Whether `el` is inside a user or assistant message of the chat. */
  private inMessage(el: Element): boolean {
    try {
      return el.closest(this.spec.userMessage) !== null || el.closest(this.spec.assistantMessage) !== null;
    } catch {
      return false;
    }
  }

  /**
   * What keeps Galamay from working on this page, by name, for the side
   * panel: not a chat page of the site, a design of the site it does not
   * support, or a part it works with that is not found (the site changed).
   * The message list counts only where a conversation is shown: a new chat
   * page may have none until the first message.
   *
   * A missing part is named only once it has been missing for
   * `PROBLEM_HOLD_MS`: a page may draw its parts again for a moment (Grok,
   * right after a first message). A page that is not a chat page of the site,
   * or a design that is not supported, is named at once. The state and the
   * side panel both follow this held answer.
   */
  problems(): PageProblem[] {
    if (!this.onRoute()) {
      this.dropProblemHolds();
      return ['off_route'];
    }
    const unsupported = this.spec.states.unsupported;
    if (unsupported && this.visible(this.one(unsupported))) {
      this.dropProblemHolds();
      return ['design'];
    }
    const missing: PageProblem[] = [];
    if (!this.one(this.spec.composer.selector)) missing.push('composer');
    if (!this.one(this.spec.messageList) && (this.chatId() !== null || this.expect !== null) && !this.emptyChatOk()) missing.push('messages');
    // A tab in the background may draw nothing: a part not found is no sign of a broken page until the tab is shown.
    if (missing.length > 0 && this.isHidden()) {
      this.setAside('problem');
      missing.length = 0;
    }
    // The site took the message Galamay sent and has not drawn it yet: a list or box it draws later is no problem.
    if (missing.length > 0 && this.sendTaken(true)) missing.length = 0;
    const now = Date.now();
    for (const p of [...this.problemSince.keys()]) {
      if (!missing.includes(p)) {
        this.problemSince.delete(p);
        this.problemHeld.delete(p);
      }
    }
    const out: PageProblem[] = [];
    let wait = Number.POSITIVE_INFINITY;
    for (const p of missing) {
      const since = this.problemSince.get(p) ?? now;
      this.problemSince.set(p, since);
      const left = PROBLEM_HOLD_MS - (now - since);
      if (left > 0) {
        wait = Math.min(wait, left);
        continue;
      }
      out.push(p);
      if (!this.problemHeld.has(p)) {
        this.problemHeld.add(p);
        this.trace.add(`problem ${p} held`);
      }
    }
    // Nothing on the page may change in the meantime: the state is looked at again when the hold ends.
    this.clearProblemTimer();
    if (wait !== Number.POSITIVE_INFINITY) {
      this.problemTimer = setTimeout(() => {
        this.problemTimer = null;
        this.evaluate();
      }, wait);
    }
    return out;
  }

  /** The site shows its empty chat (`emptyChat`) and no message of Galamay's is waiting to be drawn: no message list is expected yet. */
  private emptyChatOk(): boolean {
    return this.emptyChatShown() && this.sendWatch === null && !this.onItsWay(Date.now());
  }

  private emptyChatShown(): boolean {
    const sel = this.spec.emptyChat;
    return sel !== undefined && this.all(sel).some((el) => this.visible(el));
  }

  /**
   * A reply restored from before a reload (never seen asked on this page) is
   * not waited for in a chat the site shows as empty: nothing was sent there
   * that has a reply. Looked at for `PROBLEM_HOLD_MS` first, as the page may
   * draw its messages a moment after the empty look.
   */
  private dropEmptyRestore(): void {
    const e = this.expect;
    if (e === null || e.live || e.ask !== null || !this.emptyChatShown() || this.all(this.spec.userMessage).length > 0 || this.onItsWay(Date.now())) {
      this.emptySince = null;
      return;
    }
    const now = Date.now();
    this.emptySince ??= now;
    const left = PROBLEM_HOLD_MS - (now - this.emptySince);
    if (left > 0) {
      if (this.emptyTimer === null) {
        this.emptyTimer = setTimeout(() => {
          this.emptyTimer = null;
          this.evaluate();
        }, left);
      }
      return;
    }
    this.noteCleared('empty_chat', 'empty_chat');
    this.expect = null;
    this.current = null;
    this.emptySince = null;
    this.stalled = false;
    this.clearStall();
    this.clearSettle();
  }

  private dropProblemHolds(): void {
    this.problemSince.clear();
    this.problemHeld.clear();
    this.clearProblemTimer();
  }

  private clearProblemTimer(): void {
    if (this.problemTimer !== null) clearTimeout(this.problemTimer);
    this.problemTimer = null;
  }

  /** What the user should know about the page while Galamay works on it: the site's web search is on. */
  notes(): PageNote[] {
    const out: PageNote[] = [];
    // The tab is in the background and something waits for the page to draw: said to the user, who can open the tab.
    if (this.isHidden() && this.onRoute() && (this.setAsideHidden || this.expect !== null || this.typing > 0)) out.push('background');
    // The site's own permission card waits for an answer: only the user gives it.
    const asks = this.spec.states.needsUser;
    // Not while Galamay is about to press Skip on it by itself (`skipPending`).
    if (asks !== undefined && this.spec.states.needsUserAsks === true && this.onRoute() && this.visible(this.one(asks)) && !this.skipPending()) out.push('site_asks');
    const ws = this.spec.webSearchOn;
    if (ws === undefined || !this.onRoute()) return out;
    const text = specRegExp(ws.text, 'i');
    const on = this.all(ws.selector).some((el) => this.visible(el) && (text === null || text.test(el.textContent)));
    if (on) out.push('web_search');
    return out;
  }

  /**
   * Looks at the page the way sending and reading do and counts what it
   * finds, for the site probe (src/shared/probe.ts). It only reads: no
   * focus, no typing, no scrolling, and it works while Galamay is switched
   * off or not used in this chat. The counts come from the same lookups the
   * adapter uses (`all` with the spec's selectors, `stopEls`, `chatId`), so
   * the probe tests exactly what sending and reading rely on. The message
   * box's text is measured, never returned.
   */
  probe(): PageReading {
    this.refreshVariant();
    const spec = this.spec;
    const composers = this.all(spec.composer.selector);
    // The same control is not a send button while its text says stop (see `sendEl`).
    const sends = this.all(spec.sendButton).filter((el) => this.stopTextRe === null || !this.stopTextRe.test(el.textContent));
    const first = composers[0];
    // Counted as `composerEmpty` counts: white space alone is an empty box.
    const composerChars = first === undefined ? 0 : this.readComposer(first).trim().length;
    const checks = orderedChecks({
      composer: composers.length,
      send_button: sends.length,
      stop_button: this.stopEls().length,
      user_message: this.all(spec.userMessage).length,
      assistant_message: this.all(spec.assistantMessage).length,
      chat_id: this.chatId() === null ? 0 : 1,
    });
    return {
      checks,
      busy: this.generating(),
      composerChars,
      // Long text only: an empty chat may hold a greeting or suggestions in the list.
      hasMessages: this.all(spec.messageList).some((el) => el.textContent.replace(/\s+/g, ' ').trim().length > PROBE_MESSAGES_MIN_CHARS),
      unconfirmedSend: this.unconfirmedSend,
      looseMatch: this.looseMatch,
      hidden: this.isHidden(),
      mode: this.readMode(),
    };
  }

  /**
   * Which mode of the site the page is in, for the sites that have more than
   * one (`mode`, `modeSwitch` of the spec): the mode the site's own switch
   * shows as chosen, while it is on the page (the start page of a new chat);
   * else Task, when the page says so (`taskMode`); else the mode of the design
   * picked. Null for a site without modes.
   */
  private readMode(): SiteMode | null {
    const sw = this.spec.modeSwitch;
    if (sw !== undefined) {
      const chosen = (sel: string): boolean => this.all(sel).some((el) => this.visible(el) && el.getAttribute(sw.pressed) === 'true');
      const chat = chosen(sw.chat);
      const task = chosen(sw.task);
      if (chat !== task) return chat ? 'chat' : 'task';
    }
    const task = this.spec.taskMode;
    if (task !== undefined && this.anywhere(task).some((el) => this.visible(el))) return 'task';
    return this.spec.mode ?? null;
  }

  // ---- actions -------------------------------------------------------------

  /**
   * Types `text` into the composer and sends it. Calls run one after another.
   * `key` names the send (task and seq) the text belongs to. `session` is
   * the conversation it is meant for (`conv().session`, by default the one
   * shown when this is called): results of one chat never go into another, so
   * when the page has moved on the answer is `chat_changed` and nothing is sent.
   */
  send(text: string, key: string | null = null, files: readonly File[] = [], resend = false, session = this.sessionToken): Promise<SendResult> {
    const run = this.sendChain.then(async () => this.sendResult(await this.sendNow(text, key, files, resend, session)));
    this.sendChain = run.catch(() => undefined);
    return run;
  }

  /** Presses the provider's stop button if a reply is being written. */
  stop(): boolean {
    if (!this.on) return false;
    const btn = this.stopEl();
    if (!(btn instanceof this.win.HTMLElement)) return false;
    this.stoppedByUs = true;
    this.press(btn);
    void this.confirmStop();
    return true;
  }

  /** Says yes when the site asks whether the reply is to be stopped (`stopConfirm`): the user asked for it. */
  private async confirmStop(): Promise<void> {
    const sel = this.spec.stopConfirm;
    if (sel === undefined) return;
    const shown = (): Element | undefined => this.anywhere(sel).find((el) => this.visible(el));
    await this.waitFor(() => shown() !== undefined, STOP_ASKS_MS);
    const yes = shown();
    if (yes instanceof this.win.HTMLElement) this.press(yes);
  }

  /**
   * Chooses a mode of the site with the site's own switch (`modeSwitch`),
   * only on the start page of a new chat that holds no message, or, with
   * `anyChat` (the user allowed it), in any chat that is idle: the page is
   * ready, the AI is not writing and Galamay is not typing; the switch must
   * be on the page. Presses the button of the asked mode when it is not
   * already the chosen one, waits up to `MODE_SET_WAIT_MS` for the switch to
   * read it as chosen, and picks the page's design again. `not_available`
   * also answers a press that the switch never showed, or one that `press`
   * refused (`neverPress`). Only called for the app's `set_page_mode`.
   */
  async setMode(mode: SiteMode, anyChat = false): Promise<SetModeResult> {
    const result = await this.setModeNow(mode, anyChat);
    this.trace.add(`mode set ${mode} result=${result}${anyChat ? ' any_chat=1' : ''}`);
    return result;
  }

  /** The chosen model's name as the page shows it (`spec.model`), '' when it shows none. Read only. */
  modelName(): string {
    const sel = this.spec.model;
    if (sel === undefined || !this.started || !this.onRoute()) return '';
    const el = this.anywhere(sel).find((e) => this.visible(e));
    if (!el) return '';
    return cleanModelName(this.spec.modelFirstLine === true ? firstTextLine(el) : el.textContent);
  }

  /** The mode the page is in now (see `readMode`), for the app; null for a site without modes. */
  pageMode(): SiteMode | null {
    return this.readMode();
  }

  private async setModeNow(mode: SiteMode, anyChat: boolean): Promise<SetModeResult> {
    const sw = this.spec.modeSwitch;
    if (sw === undefined || !this.started) return 'not_available';
    if (!this.on) return 'off';
    if (this.typing > 0 || this.expect !== null) return anyChat ? 'not_ready' : 'not_start_page';
    if (anyChat) {
      if (!this.onRoute() || this.state() !== 'ready') return 'not_ready';
    } else {
      const empty = this.all(this.spec.userMessage).length === 0 && this.all(this.spec.assistantMessage).length === 0;
      if (!this.onRoute() || this.chatId() !== null || !empty) return 'not_start_page';
    }
    const shown = (): HTMLElement | null => {
      const el = this.all(sw[mode]).find((e) => this.visible(e));
      return el instanceof this.win.HTMLElement ? el : null;
    };
    const button = shown();
    if (button === null) return 'not_available';
    if (button.getAttribute(sw.pressed) === 'true') return 'already';
    if (!this.press(button)) return 'not_available';
    const chosen = await this.waitFor(() => shown()?.getAttribute(sw.pressed) === 'true', MODE_SET_WAIT_MS);
    if (!chosen) return 'not_available';
    this.refreshVariant(true);
    this.evaluate();
    return 'ok';
  }

  /** Starts a new chat with the provider's own button. */
  newChat(): boolean {
    if (!this.on || !this.spec.newChatButton) return false;
    const btn = this.one(this.spec.newChatButton) ?? this.anywhere(this.spec.newChatButton).at(0) ?? null;
    if (!(btn instanceof this.win.HTMLElement) || !this.visible(btn)) return false;
    this.press(btn);
    this.gate.newChat();
    this.newConversation();
    this.evaluate();
    return true;
  }

  // ---- internals -----------------------------------------------------------

  /**
   * Where the spec's selectors are looked for: the first match of the spec's
   * `root` (the page shown now), else the whole document. Never kept: the
   * page shown changes without a page load.
   */
  private scope(): ParentNode {
    const sel = this.spec.root;
    if (sel === undefined) return this.doc;
    try {
      return this.doc.querySelector(sel) ?? this.doc;
    } catch {
      return this.doc;
    }
  }

  /**
   * Every match in the whole document, also outside the page shown (`root`):
   * for the site's New chat button, which a sidebar beside the pages holds.
   */
  private anywhere(sel: string): Element[] {
    try {
      return Array.from(this.doc.querySelectorAll(sel));
    } catch {
      return [];
    }
  }

  private one(sel: string): Element | null {
    try {
      return this.scope().querySelector(sel);
    } catch {
      return null;
    }
  }

  private all(sel: string): Element[] {
    try {
      return Array.from(this.scope().querySelectorAll(sel));
    } catch {
      return [];
    }
  }

  /**
   * The assistant messages the page shows as replies: all that match
   * `assistantMessage`, except those inside what `assistantIgnoreWithin` names
   * (the version of a reply the site keeps but does not show). Every place that
   * picks, counts or reads a reply uses this, never `all(assistantMessage)`.
   */
  private assistants(): Element[] {
    const all = this.all(this.spec.assistantMessage);
    const hide = this.spec.assistantIgnoreWithin;
    return hide === undefined ? all : all.filter((a) => !this.matchesAbove(a, hide));
  }

  /** Whether `el` is an assistant message the page does not show (see `assistants`). */
  private notShown(el: Element): boolean {
    const hide = this.spec.assistantIgnoreWithin;
    return hide !== undefined && this.matchesAbove(el, hide);
  }

  private within(root: Element, sel: string): Element | null {
    try {
      return root.matches(sel) ? root : root.querySelector(sel);
    } catch {
      return null;
    }
  }

  /**
   * `behindDialog`: also what the site's own open dialog covers. The dialog marks the page behind it `aria-hidden`
   * (with `data-aria-hidden`), although it is still there to read. Never for something Galamay would type in or press.
   */
  private visible(el: Element | null, behindDialog = false): boolean {
    if (!el || !el.isConnected) return false;
    if (el.closest('[hidden]') || el.closest(behindDialog ? '[aria-hidden="true"]:not([data-aria-hidden="true"])' : '[aria-hidden="true"]')) return false;
    const style = this.win.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden') return false;
    if (this.spec.strictVisibility) {
      const box = el.getBoundingClientRect();
      if (box.width <= 0 || box.height <= 0) return false;
    }
    return true;
  }

  private enabled(el: Element | null): el is HTMLElement {
    if (!(el instanceof this.win.HTMLElement) || !this.visible(el)) return false;
    if ((el as HTMLButtonElement).disabled) return false;
    return el.getAttribute('aria-disabled') !== 'true';
  }

  /** The stop controls while they are shown (and, where the spec says so, while their text says stop). */
  private stopEls(): Element[] {
    const out: Element[] = [];
    for (const el of this.all(this.spec.stopButton)) {
      if (!this.visible(el)) continue;
      if (this.stopTextRe !== null && !this.stopTextRe.test(el.textContent)) continue;
      // One control for send and stop: it is the send control while text waits in the composer.
      if (this.spec.stopOnlyWhileComposerEmpty === true && !this.composerEmpty()) continue;
      out.push(el);
    }
    return out;
  }

  /** The stop control while it is shown. */
  private stopEl(): Element | null {
    return this.stopEls()[0] ?? null;
  }

  /** The send control; never the same control while it is the stop button. */
  private sendEl(): Element | null {
    const el = this.one(this.spec.sendButton);
    if (el !== null && this.stopTextRe !== null && this.stopTextRe.test(el.textContent)) return null;
    return el;
  }

  private generating(): boolean {
    const on = this.stopEl() !== null;
    if (on && this.sendWatch !== null) this.sendWatch.stopSeen = true;
    // Noted when the stop control appears or goes, not each time it is looked at.
    if (on !== this.lastStop) {
      this.lastStop = on;
      this.trace.add(`stop shown=${on}`);
      if (!on) this.noExpectNoted = false;
    }
    return on;
  }

  private readComposer(el: Element): string {
    if (el instanceof this.win.HTMLTextAreaElement || el instanceof this.win.HTMLInputElement) return el.value;
    // Editors write runs of spaces as no-break spaces.
    return readEditable(el).replace(/\u00a0/g, ' ');
  }

  /** A rich editor (contenteditable). Checked by attribute as well, for engines without isContentEditable. */
  private editable(el: Element): el is HTMLElement {
    return (
      el instanceof this.win.HTMLElement &&
      (el.isContentEditable || el.closest('[contenteditable]:not([contenteditable="false"])') !== null)
    );
  }

  /** The composer now holds exactly `text` (up to surrounding whitespace and no-break spaces). */
  private composerHolds(text: string): boolean {
    const el = this.one(this.spec.composer.selector);
    if (el === null) return false;
    const want = this.editable(el) ? text.replace(/\u00a0/g, ' ') : text;
    return normalize(this.readComposer(el)) === normalize(want);
  }

  private composerEmpty(): boolean {
    const el = this.one(this.spec.composer.selector);
    return el !== null && this.readComposer(el).trim() === '';
  }

  /** The site turned inserted text into an attachment (a pasted text chip, a file card). */
  private attachmentShown(): boolean {
    return this.attachmentCount() > this.attachBase;
  }

  private attachmentCount(): number {
    return this.inBox(this.spec.composer.attachment).length;
  }

  /**
   * What `sel` finds in the message box. A site may draw a file in a sent
   * message as it does in the box (claude.ai, read live on 2026-12-25): what
   * lies in the list of messages is not in the box, unless the box is too.
   */
  private inBox(sel: string | undefined): Element[] {
    if (sel === undefined) return [];
    const lists = this.all(this.spec.messageList).filter((l) => !this.all(this.spec.composer.selector).some((c) => l.contains(c)));
    return this.all(sel).filter((el) => this.visible(el) && !lists.some((l) => l.contains(el)));
  }

  /** How many attachments the files Galamay attached to this send account for (see `attachmentShown`). */
  private attachBase = 0;

  /** Removes attachments the site made of inserted text, with the site's own remove control. */
  private async removeAttachments(): Promise<void> {
    const sel = this.spec.composer.attachmentRemove;
    if (sel === undefined) return;
    for (const btn of this.inBox(sel).slice(this.attachBase, this.attachBase + 5)) {
      if (btn instanceof this.win.HTMLElement) this.press(btn);
    }
    await this.waitFor(() => !this.attachmentShown(), 1000);
  }

  /** The ways text goes into this composer, in order. Never a paste unless the spec lists it. */
  private insertions(el: Element): Insertion[] {
    const listed = this.spec.composer.insert;
    if (listed !== undefined && listed.length > 0) return listed;
    if (el instanceof this.win.HTMLTextAreaElement || el instanceof this.win.HTMLInputElement) return [{ via: 'value' }];
    return [{ via: 'execCommand' }, { via: 'beforeinput' }];
  }

  private fits(way: Insertion, text: string): boolean {
    if (way.via !== 'paste') return true;
    if (way.maxChars !== undefined && text.length > way.maxChars) return false;
    if (way.maxBytes !== undefined && utf8Bytes(text) > way.maxBytes) return false;
    return true;
  }

  private selectAll(el: Element): void {
    const sel = this.win.getSelection();
    if (!sel) return;
    const range = this.doc.createRange();
    range.selectNodeContents(el);
    sel.removeAllRanges();
    sel.addRange(range);
  }

  /** The browser's own editing command; false when the engine has none or it did nothing. */
  private exec(command: string, value?: string): boolean {
    const exec: unknown = Reflect.get(this.doc, 'execCommand');
    if (typeof exec !== 'function') return false;
    try {
      return Reflect.apply(exec, this.doc, value === undefined ? [command, false] : [command, false, value]) === true;
    } catch {
      return false;
    }
  }

  private setValue(el: HTMLTextAreaElement | HTMLInputElement, text: string): void {
    el.focus();
    // The element's own setter: a page that wrapped `value` on the element does not see the change as its own.
    const proto = el instanceof this.win.HTMLTextAreaElement ? this.win.HTMLTextAreaElement.prototype : this.win.HTMLInputElement.prototype;
    Reflect.set(proto, 'value', text, el);
    el.dispatchEvent(new this.win.Event('input', { bubbles: true }));
    el.dispatchEvent(new this.win.Event('change', { bubbles: true }));
  }

  /** Empties the composer through the ways its editor takes. True when it reads empty afterwards. */
  private async clearComposer(): Promise<boolean> {
    const el = this.one(this.spec.composer.selector);
    if (el === null) return false;
    if (this.readComposer(el).trim() === '') return true;
    if (el instanceof this.win.HTMLTextAreaElement || el instanceof this.win.HTMLInputElement) {
      this.setValue(el, '');
      return this.composerEmpty();
    }
    if (!this.editable(el)) return false;
    el.focus();
    this.selectAll(el);
    this.exec('delete');
    if (this.composerEmpty()) return true;
    // Editors that take only input events (Lexical); the selection may need a moment to reach their model.
    for (let i = 0; i < 2; i++) {
      this.selectAll(el);
      el.dispatchEvent(new this.win.InputEvent('beforeinput', { inputType: 'deleteContentBackward', bubbles: true, cancelable: true }));
      if (await this.waitFor(() => this.composerEmpty(), 300)) return true;
    }
    return this.composerEmpty();
  }

  /** One way of putting `text` in place of everything in the composer. */
  private async insertBy(way: Insertion, el: Element, text: string): Promise<void> {
    if (way.via === 'value') {
      if (el instanceof this.win.HTMLTextAreaElement || el instanceof this.win.HTMLInputElement) this.setValue(el, text);
      return;
    }
    if (!this.editable(el)) return;
    el.focus();
    this.selectAll(el);
    switch (way.via) {
      case 'execCommand':
        this.exec('insertText', text);
        return;
      case 'lines': {
        this.exec('delete');
        text.split('\n').forEach((line, i) => {
          if (i > 0) this.exec('insertParagraph');
          if (line !== '') this.exec('insertText', line);
        });
        return;
      }
      case 'beforeinput': {
        const ev = new this.win.InputEvent('beforeinput', { inputType: 'insertText', data: text, bubbles: true, cancelable: true });
        el.dispatchEvent(ev);
        // The editor applies a change it took a moment later.
        if (ev.defaultPrevented) await this.waitFor(() => this.composerHolds(text) || this.attachmentShown(), 1000);
        return;
      }
      case 'paste': {
        if (!('DataTransfer' in this.win) || !('ClipboardEvent' in this.win)) return;
        const data = new this.win.DataTransfer();
        data.setData('text/plain', text);
        const ev = new this.win.ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true });
        el.dispatchEvent(ev);
        if (ev.defaultPrevented) await this.waitFor(() => this.composerHolds(text) || this.attachmentShown(), 1000);
        return;
      }
    }
  }

  /**
   * Puts `text` in place of everything in the composer, through the ways
   * the spec lists, in order, until the composer reads back exactly `text`.
   * A way that changed the composer without getting the text in is undone
   * before the next one. When the site turns the text into an attachment, the
   * attachment is removed and nothing more is tried. When no way gets the
   * text in, the composer is put back as it was (empty for Galamay's own
   * sends) and nothing is sent. With `session`, only as long as the page shows
   * that conversation: what the message box of another one holds is left
   * alone, but for exactly this text.
   */
  private async writeComposer(el: Element, text: string, session?: string): Promise<WriteResult> {
    const before = this.readComposer(el);
    // Attachments already there (a file of the user's) are not made of this text, and stay.
    const base = this.attachBase;
    this.attachBase = Math.max(base, this.attachmentCount());
    let result: WriteResult;
    try {
      result = await this.tryWays(el, text, true, session);
    } finally {
      this.attachBase = base;
    }
    if (result === 'ok' || result === 'moved') return result;
    // A draft in the box of another chat is not written over.
    if (session !== undefined && !this.stays(session)) return 'moved';
    if (before.trim() !== '' && !this.composerHolds(before)) {
      // What the user had typed goes back, if any way takes it.
      const now = this.one(this.spec.composer.selector);
      if (now !== null) await this.tryWays(now, before, false, session);
    }
    return result;
  }

  /** `note`: the way is put in the trace (not for text only put back as the user had it). */
  private async tryWays(el: Element, text: string, note = true, session = this.sessionToken): Promise<WriteResult> {
    const start = this.readComposer(el);
    let waited = false;
    for (const way of this.insertions(el)) {
      if (!this.fits(way, text)) continue;
      // Emptying the box may take a moment, and the page may have gone on meanwhile.
      if (waited && !this.stays(session)) return 'moved';
      const target = this.one(this.spec.composer.selector) ?? el;
      await this.insertBy(way, target, text);
      // An id that arrived is still being judged: a text that is in may stay for that long, and nothing else is tried or emptied.
      const moved = this.moved(session);
      const there = this.composerHolds(text);
      if (moved || (this.judging !== null && !there)) {
        if (note) this.trace.add(`send typed via=${way.via} ok=moved`);
        // Galamay's own text goes; a draft of the user's that is put back is never thrown away.
        if (there && note) await this.clearComposer();
        return 'moved';
      }
      if (this.attachmentShown()) {
        if (note) this.trace.add(`send typed via=${way.via} ok=false`);
        await this.removeAttachments();
        if (!this.stays(session) && !this.composerHolds(text)) return 'moved';
        await this.clearComposer();
        return 'attachment';
      }
      const holds = this.composerHolds(text);
      if (note) this.trace.add(`send typed via=${way.via} ok=${holds}`);
      if (holds) return 'ok';
      // Not in as text. Anything this way left behind goes before the next way is tried.
      const now = this.one(this.spec.composer.selector);
      if (now !== null && normalize(this.readComposer(now)) !== normalize(start)) {
        waited = true;
        if (!(await this.clearComposer())) break;
      }
    }
    if (waited && !this.stays(session)) return 'moved';
    await this.clearComposer();
    return 'not_inserted';
  }

  /**
   * Resolves true as soon as `cond` holds, false after `timeoutMs`. Checked
   * after every DOM change the adapter observes (see `evaluate`), and every
   * 100 ms for when the page is let go and nothing is observed.
   */
  private waitFor(cond: () => boolean, timeoutMs: number): Promise<boolean> {
    if (cond()) return Promise.resolve(true);
    return new Promise((resolve) => {
      const finish = (v: boolean): void => {
        clearTimeout(timer);
        clearInterval(poll);
        this.waiters.delete(waiter);
        resolve(v);
      };
      const waiter = { check: (): void => (cond() ? finish(true) : undefined), cancel: (): void => finish(false) };
      const timer = setTimeout(() => finish(cond()), timeoutMs);
      // While the page is let go (no observer) nothing calls `check`: look now and then, too.
      const poll = setInterval(waiter.check, 100);
      this.waiters.add(waiter);
    });
  }
  /** Notes how a send ended, as one fixed word: our own error words as they are, anything else (a sentence with a site's name in it) as `other`. */
  private sendResult(r: SendResult): SendResult {
    const word = r.ok ? 'ok' : r.error.startsWith('The message is ') ? 'too_long' : /^[a-z0-9_]{1,40}$/.test(r.error) ? r.error : 'other';
    this.trace.add(`send result=${word}`);
    return r;
  }

  private async sendNow(text: string, key: string | null, files: readonly File[], resend: boolean, session: string): Promise<SendResult> {
    if (!this.started) return { ok: false, error: 'adapter_stopped' };
    if (!this.on) return { ok: false, error: this.offError };
    if (!this.stays(session)) return this.left(session);
    this.typing++;
    this.unmatched = new Set();
    try {
      return this.sendEnded(await this.typeAndSend(text, key, files, resend, session));
    } finally {
      this.unmatched = null;
      this.sendWatch = null;
      this.attachBase = 0;
      this.typing--;
      this.maybeHalt();
    }
  }

  /** Files the site shows as taken into the composer (`attach.added`). */
  private filesShown(): number {
    const a = this.spec.attach;
    return typeof a === 'string' ? 0 : this.inBox(a.added).length;
  }

  /**
   * Puts `files` into the composer: the site's recorded way first, if it has
   * one, then the generic chain (src/content/attach.ts). Returns null when
   * every file was taken, or the words for why not; whatever a failed way
   * added is taken out again, so nothing goes out with a later message. When
   * the page goes on to another chat than `session`, it stops there and takes
   * out only what shows one of their names: anything else in that message box
   * is not theirs.
   */
  private async attachFiles(composer: Element, files: readonly File[], session: string): Promise<string | null> {
    const gone = (): boolean => !this.stays(session);
    const a = this.spec.attach;
    this.attachedRemove = null;
    this.handedOver = false;
    const tried: string[] = [];
    if (a === 'none') return ATTACH_WORDS.notTaken(this.spec.name, []);
    if (typeof a !== 'string' && typeof this.win.DataTransfer === 'function') {
      const refusedShown = (): boolean => a.refused !== undefined && this.all(a.refused).some((el) => this.visible(el));
      for (const way of a.via) {
        if (gone()) return this.left(session).error;
        const before = this.filesShown();
        // A refusal still shown from an earlier attempt is not this one's; a file not taken in time still fails.
        const stale = refusedShown();
        const refused = (): boolean => !stale && refusedShown();
        const dt = new this.win.DataTransfer();
        for (const f of files) dt.items.add(f);
        if (way === 'input') {
          const input = a.input === undefined ? null : this.one(a.input);
          if (!(input instanceof this.win.HTMLInputElement) || input.type !== 'file') continue;
          input.files = dt.files;
          input.dispatchEvent(new this.win.Event('input', { bubbles: true }));
          input.dispatchEvent(new this.win.Event('change', { bubbles: true }));
        } else if (way === 'paste') {
          composer.dispatchEvent(new this.win.ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: dt }));
        } else {
          for (const type of ['dragenter', 'dragover', 'drop']) {
            composer.dispatchEvent(new this.win.DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: dt }));
          }
        }
        this.handedOver = true;
        tried.push(`the recorded ${WAY_WORDS[way]}`);
        // `judging` and the token are looked at, not the page: this runs on each of its changes.
        const away = (): boolean => this.sessionToken !== session || this.judging !== null;
        const ours = (): boolean => this.filesNamed(a, files).length > 0;
        const taken = await this.waitFor(() => away() || refused() || this.filesShown() >= before + files.length, a.waitMs ?? 15_000);
        if (gone()) {
          // The site may put them into the message box of the chat shown now, once they are uploaded.
          await this.waitFor(ours, FOLLOWED_FILES_MS);
          this.removeNamed(a, files);
          return this.left(session).error;
        }
        if (taken && !refused()) {
          // In another chat's message box only the files known by their names are these.
          this.attachedRemove = async () => (this.stays(session) ? this.removeFiles() : this.removeNamed(a, files));
          return null;
        }
        const wasRefused = refused();
        await this.removeFiles();
        if (wasRefused) return ATTACH_WORDS.refused(this.spec.name, 'the site showed its refusal');
      }
    }
    // The generic chain: the site's file input, a paste, a drop, each once.
    // Text already in the box is the user's: it is never emptied (only with "Attach a page" can it hold any).
    const draft = this.readComposer(composer).trim() !== '';
    const out = await attachGeneric(
      {
        win: this.win,
        composer: () => this.one(this.spec.composer.selector),
        readComposer: () => {
          const el = this.one(this.spec.composer.selector);
          return el === null ? '' : this.readComposer(el);
        },
        clearComposer: () => (draft ? Promise.resolve() : this.clearComposer()),
        visible: (el) => this.visible(el),
        press: (el) => this.press(el),
        root: () => this.scope(),
        gone,
      },
      files,
      this.attachTimes,
    );
    if (gone()) return this.left(session).error;
    if (out.ok || out.tried.length > 0) this.handedOver = true;
    if (out.ok) {
      this.attachedRemove = out.remove;
      return null;
    }
    if (out.refusal !== null) return ATTACH_WORDS.refused(this.spec.name, out.refusal);
    return ATTACH_WORDS.notTaken(this.spec.name, [...tried, ...out.tried.map((w) => WAY_WORDS[w])]);
  }

  private readonly attachTimes: AttachTimes;

  /** Takes out again the files this send attached, by the way they went in. */
  private attachedRemove: (() => Promise<void>) | null = null;

  /** Takes every file out of the composer again with the site's recorded remove control. */
  private async removeFiles(): Promise<void> {
    const a = this.spec.attach;
    if (typeof a === 'string' || a.remove === undefined) return;
    for (const btn of this.inBox(a.remove).slice(0, 2 * ATTACHMENTS_MAX)) {
      if (btn instanceof this.win.HTMLElement) this.press(btn);
    }
    await this.waitFor(() => this.filesShown() === 0, 1000);
  }

  /** What the message box shows of `files`, by their names (the site's recorded parts). */
  private filesNamed(a: AttachRecipe, files: readonly File[]): Element[] {
    const names = files.map((f) => f.name.toLowerCase());
    return this.all(a.added).filter((el) => {
      const said = [el, ...el.querySelectorAll('*')].map((e) => ['title', 'aria-label', 'alt'].map((n) => e.getAttribute(n) ?? '').join(' ')).join(' ');
      const words = `${el.textContent} ${said}`.toLowerCase();
      return names.some((n) => words.includes(n));
    });
  }

  /** Takes `files` out of a message box that may hold others: only what shows one of their names. */
  private removeNamed(a: AttachRecipe, files: readonly File[]): void {
    if (a.remove === undefined) return;
    const buttons = this.inBox(a.remove);
    for (const el of this.filesNamed(a, files)) {
      const btn = buttons.find((b) => el.contains(b));
      if (btn instanceof this.win.HTMLElement) this.press(btn);
    }
  }

  /** The chat shown when Galamay began to type or attach something on a page that is let go: nothing tells there that the chat changed, so the address is compared. */
  private sayChat: string | null = null;

  /** Whether the page has gone on to another conversation than `session`, looked at now. A new chat that gets its id is the same one. */
  private moved(session: string): boolean {
    this.evaluate();
    return this.isAway(session);
  }

  private isAway(session: string): boolean {
    return this.sessionToken !== session || (!this.attached && this.chatId() !== this.sayChat);
  }

  /** Whether the page shows conversation `session` for certain: not another one, and no id that is still being judged. */
  private stays(session: string): boolean {
    return !this.moved(session) && this.judging === null;
  }

  /** Resolves when no id is being judged any more. */
  private async judged(): Promise<void> {
    if (this.judging !== null) await this.waitFor(() => this.judging === null, ID_BLANK_MS + 1000);
  }

  /** The answer for a send whose conversation is not shown, or not for certain: then it is tried again, as in a busy chat. */
  private left(session: string): SendResult & { ok: false } {
    return { ok: false, error: this.isAway(session) ? 'chat_changed' : 'chat_busy' };
  }

  private async typeAndSend(text: string, key: string | null, files: readonly File[], resend: boolean, session: string): Promise<SendResult> {
    // The user's page file may be in the box, where the site need not show it: held like a box the user is typing in.
    if (this.pageFileWaiting()) return { ok: false, error: 'composer_not_empty' };
    const state = this.state();
    // `resend`: a send again after a speed limit (see `capRetry`). The page may still show the notice, or wait for a reply that never came.
    if (resend ? this.capSituation() === 'other' : state !== 'ready') return { ok: false, error: `provider_${state}` };
    const max = this.spec.composer.maxChars;
    if (max !== undefined && text.length > max) {
      // Nothing is typed: the site would cut the text or refuse it.
      return { ok: false, error: `The message is ${String(text.length)} characters long; ${this.spec.name} takes at most ${String(max)} in one message. Nothing was typed.` };
    }
    const composer = this.one(this.spec.composer.selector);
    if (!composer) return { ok: false, error: 'composer_not_found' };
    // An attachment waiting in the composer would go out with the text.
    if (this.readComposer(composer).trim() !== '' || this.attachmentShown() || this.filesShown() > 0) return { ok: false, error: 'composer_not_empty' };
    // Galamay's own text: the instruction block is never put in front of it here.
    this.trace.add(`send start kind=send chars=${text.length} first=false`);
    if (files.length > 0) {
      // Files first: if any one is not taken, nothing is typed and nothing goes out.
      const why = await this.attachFiles(composer, files, session);
      if (why !== null) return { ok: false, error: why };
      // From here on the files' own cards are expected; only more of them mean the text became one.
      this.attachBase = this.attachmentCount();
      const r = await this.typeOwn(composer, text, key, session, true);
      if (!r.ok) await this.attachedRemove?.();
      this.attachedRemove = null;
      return r;
    }
    return this.typeOwn(composer, text, key, session);
  }

  private async typeOwn(composer: Element, text: string, key: string | null, session: string, withFiles = false): Promise<SendResult> {

    const started = Date.now();
    // From here on the text is Galamay's own, whichever way it goes out.
    const own: OwnText = { key, session, text, sent: false, waits: true, until: Number.POSITIVE_INFINITY };
    this.keepOwn(own);
    const forget = (): void => {
      this.ownTexts = this.ownTexts.filter((o) => o !== own);
    };
    /** Typed, but not seen sent: final, never typed again; still recognised if it goes out later. */
    const notSent = (): SendResult => {
      own.until = Date.now() + OWN_KEEP_MS;
      return { ok: false, error: 'not_sent' };
    };

    // Read through a function: the page may mark it sent while this waits, which narrowing does not see.
    const isSent = (): boolean => own.sent;
    const written = await this.writeComposer(composer, text, session);
    if (isSent()) return { ok: true };
    if (written === 'moved') {
      forget();
      return this.left(session);
    }
    if (written !== 'ok') {
      // The text did not arrive as text; the composer was emptied again and nothing went out.
      forget();
      return { ok: false, error: written === 'attachment' ? 'pasted_as_attachment' : 'not_inserted' };
    }
    // With files, the send button may stay off while they upload.
    const canSend = await this.waitFor(() => isSent() || this.enabled(this.sendEl()), withFiles ? UPLOAD_WAIT_MS : 3000);
    await this.judged();
    const stays = this.stays(session);
    // Sent meanwhile (the user pressed Enter on it): that is this send, and it went out once.
    if (isSent()) return { ok: true };
    if (!stays) {
      if (this.composerHolds(text)) await this.clearComposer();
      forget();
      return this.left(session);
    }
    const now = this.one(this.spec.composer.selector);
    const holds = now !== null && normalize(this.readComposer(now)) === normalize(text);
    if (!holds) {
      if (now !== null && this.readComposer(now).trim() !== '') {
        // The user changed the composer meanwhile: leave their text alone. Nothing of ours goes out as it was typed.
        forget();
        return { ok: false, error: 'composer_changed' };
      }
      // The composer emptied: the page may be sending it. Only seeing it sent counts.
      this.watchSend(started, null);
      if (await this.waitFor(() => own.sent, 10_000)) return { ok: true };
      return (await this.waitTaken(() => own.sent)) ? { ok: true } : notSent();
    }
    const btn = this.sendEl();
    if (!canSend || !this.enabled(btn)) {
      await this.clearComposer();
      forget();
      return { ok: false, error: 'send_button_unavailable' };
    }
    this.trace.add('send pressed n=1');
    own.waits = false;
    this.watchSend(started, null);
    this.press(btn);
    if (await this.pressUntilSent(own, session)) return { ok: true };
    if (await this.sentWhenShown(own, session)) return { ok: true };
    // Pressed, and the user opened another chat with the text still in the box: it does not stay there.
    if (!this.stays(session) && this.composerHolds(text)) await this.clearComposer();
    return notSent();
  }

  /**
   * A site may do nothing with a press while its tab is in the background, not
   * even empty the message box, and send the message the moment the tab is
   * shown (seen on Z.ai). So a send that was pressed and not seen sent there is
   * not judged until the tab is shown: then it is seen, or the text still in
   * the box is pressed again. Not when the page drew a message it could not
   * match, nor once Galamay is switched off or lets the page go.
   */
  private async sentWhenShown(own: OwnText, session: string): Promise<boolean> {
    const parked = (): boolean =>
      this.isHidden() && !own.sent && this.started && this.on && !this.drewAnother();
    if (!parked()) return false;
    this.setAside('unconfirmed_send');
    if (own.key !== null) this.hooks.onSendParked?.(own.key, true);
    try {
      while (parked()) {
        await this.waitFor(() => !parked(), PARKED_LOOK_MS);
        if (own.sent) return true;
        if (this.isHidden()) continue;
        this.trace.add('send looked at again, tab shown');
        if (await this.pressLoop(own, session, true)) return true;
      }
      return own.sent;
    } finally {
      if (own.key !== null) this.hooks.onSendParked?.(own.key, false);
    }
  }

  /**
   * Waits up to 10 s for `own` to be seen sent after its send button was
   * pressed. A page can take the press without sending (seen on Gemini: the
   * text stayed in the composer with the send button on): while the composer
   * still reads exactly that text, no reply is being written and the button is
   * on, the button is pressed again, at most `SEND_PRESSES` times in all, and
   * much later on a page that was slow (`SEND_SLOW_REPRESS_MS`).
   */
  private async pressUntilSent(own: { readonly text: string; readonly sent: boolean }, session: string): Promise<boolean> {
    if (await this.pressLoop(own, session)) return true;
    // The site may have taken it and not drawn it yet: waited for longer (`SEND_TAKEN_WAIT_MS`).
    return this.waitTaken(() => own.sent);
  }

  /** From the press of the send button: what is needed to tell that the site took the message (see `sendTaken`). */
  private watchSend(started: number, intent: Intent | null): void {
    this.sendWatch = { started, id: this.chatId(), stopSeen: false, noted: false, intent };
  }

  /**
   * The site has taken the message Galamay sent: the message box is empty
   * after the press, and the address got a chat id it did not have (the site
   * opened the chat at once), or the stop control showed. The row of the
   * message may be drawn much later. `note`: written to the trace, once.
   */
  private sendTaken(note: boolean): boolean {
    const w = this.sendWatch;
    if (w === null || !this.composerEmpty()) return false;
    const why = w.id === null && this.chatId() !== null ? 'id_arrived' : w.stopSeen ? 'stop_shown' : null;
    if (why === null) return false;
    if (note && !w.noted) {
      w.noted = true;
      this.trace.add(`send taken why=${why}`);
    }
    return true;
  }

  /** After the usual limit: waits on for the row of a message the site took, up to `SEND_TAKEN_WAIT_MS` from the start of the send. */
  private async waitTaken(sent: () => boolean): Promise<boolean> {
    const w = this.sendWatch;
    // A new message was drawn but is not the one sent: the site draws its messages another way, and waiting would not change that.
    if (w === null || this.drewAnother()) return false;
    // Looked at now: on a page that has been still since the send, nothing else would have noted the stop control.
    this.generating();
    if (!this.sendTaken(true)) return false;
    if (w.intent !== null) w.intent.keepUntil = Date.now() + SEND_TAKEN_KEEP_MS;
    return this.waitFor(sent, Math.max(0, w.started + SEND_TAKEN_WAIT_MS - Date.now()));
  }

  /** `wasHidden`: the tab was in the background after the press, so the page may still act on it. */
  private async pressLoop(own: { readonly text: string; readonly sent: boolean }, session: string, wasHidden = false): Promise<boolean> {
    const began = Date.now();
    let pressed = began;
    let slow = wasHidden;
    const left = (): number => began + (slow ? SEND_SLOW_WAIT_MS : SEND_WAIT_MS) - Date.now();
    for (let press = 1; ; ) {
      const look = Math.min(SEND_LOOK_MS, Math.max(0, left()));
      const from = Date.now();
      if (await this.waitFor(() => own.sent, look)) return true;
      if (!slow && !this.isHidden() && Date.now() - from - look > SEND_LATE_MS) {
        slow = true;
        this.trace.add('send waits longer why=slow_page');
      }
      // Hidden again: the caller waits for the next time it is shown.
      if (left() <= 0 || (wasHidden && this.isHidden())) return own.sent;
      const btn = this.sendEl();
      // In a background tab a press may be waiting in the page for the tab to be shown: a second one could send twice.
      if (!this.stays(session) || this.isHidden() || press >= SEND_PRESSES || !this.composerHolds(own.text) || this.generating()) {
        return this.waitFor(() => own.sent, left());
      }
      if (Date.now() - pressed < (slow ? SEND_SLOW_REPRESS_MS : SEND_REPRESS_MS) || !this.enabled(btn)) continue;
      press++;
      pressed = Date.now();
      this.trace.add(`send pressed n=${press}`);
      this.press(btn);
    }
  }

  /** The chat is free for a message of Galamay's: no reply being written, nothing in the message box, nothing being typed. */
  isFree(): boolean {
    return this.on && this.judging === null && !this.pageFileWaiting() && this.typing === 0 && this.state() === 'ready' && this.composerEmpty() && !this.attachmentShown() && this.filesShown() === 0;
  }

  /**
   * "Send now" from the side panel: Galamay's own text that was typed but not
   * seen sent, still exactly in the composer, is sent with the send button.
   * False when the composer holds anything else, or nothing of Galamay's.
   */
  sendTyped(): boolean {
    if (!this.on || this.typing > 0 || this.generating() || this.pageFileWaiting()) return false;
    const now = Date.now();
    const own = this.ownTexts.filter((o) => !o.sent && o.until >= now).at(-1);
    const btn = this.sendEl();
    // Not in another chat: the text may still stand in a message box the site shares between chats.
    if (own === undefined || !this.stays(own.session) || !this.composerHolds(own.text) || !this.enabled(btn)) return false;
    this.press(btn);
    return true;
  }

  /** Remembers the text of a `say` that was not seen sent. */
  private keepUnsentSay(text: string): void {
    const now = Date.now();
    this.unsentSays = this.unsentSays.filter((s) => s.until >= now).slice(-19);
    this.unsentSays.push({ key: this.textKey(text), until: now + OWN_KEEP_MS });
  }

  /** Whether `text` is exactly that of a `say` not seen sent; it is taken off the list. */
  private takeUnsentSay(text: string): boolean {
    const key = this.textKey(text);
    const i = this.unsentSays.findIndex((s) => s.until >= Date.now() && s.key === key);
    if (i < 0) return false;
    this.unsentSays.splice(i, 1);
    return true;
  }

  /** Remembers text Galamay typed; old entries that were never seen sent are let go. */
  private keepOwn(own: OwnText): void {
    const now = Date.now();
    this.ownTexts = [...this.ownTexts.filter((o) => o.until >= now).slice(-19), own];
  }

  /**
   * Galamay's own text that has not been seen sent yet and reads exactly as
   * `text` (the normal rule: `textKey`). Sent again with the same words, it is the newest one.
   *
   * `cut`: the message on the page shows only the start of what it holds (the
   * site's "show more" control is there, see `isCut`). Its text then also
   * counts when it is the start of the text, at least `OWN_TEXT_CUT_MIN_CHARS`
   * long (the newest such text wins).
   */
  private ownText(text: string, cut = false): OwnText | null {
    const n = normalize(text);
    const c = this.textKey(text);
    const now = Date.now();
    const exact = this.ownTexts.findLast((o) => !o.sent && o.until >= now && (normalize(o.text) === n || this.textKey(o.text) === c));
    if (exact !== undefined) return exact;
    if (cut) {
      const start = this.ownTexts.findLast((o) => !o.sent && o.until >= now && this.isStartOf(c, this.textKey(o.text)));
      if (start !== undefined) return start;
    }
    return null;
  }

  /**
   * The tolerant rules, for a message drawn on the page that the normal rule
   * did not take as Galamay's own text: only the one send in progress is
   * matched this way, never an older text that was not seen sent. First, on a
   * site that draws sent messages as markdown (`ownTextMatch: 'letters'`), the
   * same first and last letters and about the same length (`sameOutline`: such
   * a page drops what markdown hides, the tag of a code fence, the address of
   * a link, and may add words of its own inside, the header of a code box).
   * Then, for every site, `looksLikeSent` (src/shared/own-text.ts): most of the
   * sent lines in order. This wraps `sameOutline`, it does not replace it: that
   * rule also takes short texts, which `looksLikeSent` never does.
   */
  private ownAlike(text: string, cut: boolean): OwnText | null {
    const inFlight = this.ownTexts.filter((o) => !o.sent && o.until === Number.POSITIVE_INFINITY).at(-1);
    if (inFlight === undefined) return null;
    if (this.spec.ownTextMatch === 'letters' && sameOutline(lettersOnly(inFlight.text), lettersOnly(text))) return inFlight;
    return looksLikeSent(text, inFlight.text, { cut }) ? inFlight : null;
  }

  /** Galamay's own text that the message `text` on the page is: by the normal rule, else by a tolerant one (`alike`). */
  private ownDrawn(text: string, cut: boolean): { own: OwnText; match: 'exact' | 'alike' } | null {
    const exact = this.ownText(text, cut);
    if (exact !== null) return { own: exact, match: 'exact' };
    const alike = this.ownAlike(text, cut);
    return alike === null ? null : { own: alike, match: 'alike' };
  }

  /**
   * What is compared when a page draws a sent message its own way: the text
   * without white space, or only its letters and digits where the spec says
   * the site draws user messages as markdown. A text without any letter or
   * digit is compared without white space in either case.
   */
  private textKey(s: string): string {
    if (this.spec.ownTextMatch === 'letters') {
      const k = lettersOnly(withoutFenceTags(s));
      if (k !== '') return k;
    }
    return compact(s);
  }

  /**
   * The text of a user message as sent: from the place the spec names, else
   * the whole element. Where the spec names a place and the page has not put
   * it in yet, the message has no text yet (it is looked at again): the rest
   * of the element can hold other words (an icon name such as "more_vert").
   */
  private userTextOf(el: Element): string {
    const u = this.spec.userText;
    if (u === undefined) return toPlainText(el);
    const at = this.within(el, u.selector);
    if (at === null) return '';
    const t = u.lines ? this.lineTexts(at, u.lines) : u.markdown ? this.markdownText(at) : u.breaks ? readEditable(at) : toPlainText(at, u.ignore);
    return unescaped([(this.userStripRe ? t.replace(this.userStripRe, '') : t).trim()])[0] as string;
  }

  /**
   * The text of a user message the site draws as markdown, read the way a
   * reply is read (code boxes come back as fences with their language, the
   * "plain pre" and `code[data-language]` cases included).
   */
  private markdownText(at: Element): string {
    const u = this.spec.userText;
    return readReply(at, {
      extract: 'markdown',
      ...(u?.ignore !== undefined ? { replyIgnore: u.ignore } : {}),
      ...(this.spec.codeBlock !== undefined ? { codeBlock: this.spec.codeBlock } : {}),
      ...(this.spec.inlineCode !== undefined ? { inlineCode: this.spec.inlineCode } : {}),
    });
  }

  /**
   * One line element of a markdown message read on its own, as it reads in
   * the whole message: a list is read from its parent's side (a list read as
   * the root of a reading has no markers), so the element is read inside a
   * copy of its own.
   */
  private markdownLine(el: Element): string {
    const holder = this.doc.createElement('div');
    holder.append(el.cloneNode(true));
    return this.markdownText(holder);
  }

  /**
   * Whether the site shows only the start of this user message: its own
   * "show more" control (`userText.cut`) is in the message, outside the text
   * element. Galamay only looks for it; it never clicks it.
   */
  private isCut(el: Element): boolean {
    const u = this.spec.userText;
    if (u?.cut === undefined || u.cut === '') return false;
    const at = this.within(el, u.selector);
    try {
      return Array.from(el.querySelectorAll(u.cut)).some((b) => at === null || !at.contains(b));
    } catch {
      return false;
    }
  }

  /**
   * Whether the key `shown` (of a cut message's text) is the start of the key
   * `typed`, and long enough to say anything (`OWN_TEXT_CUT_MIN_CHARS`). Both
   * are keys of `textKey`.
   */
  private isStartOf(shown: string, typed: string): boolean {
    return shown.length >= OWN_TEXT_CUT_MIN_CHARS && typed.startsWith(shown);
  }

  /**
   * A cut message's text `shown` counts as Galamay's own: it is long enough,
   * and, when the text Galamay sent is known (`sent`), its start, or (the
   * tolerant rule, for a page that draws the start its own way) most of the
   * sent lines that fall within it (`looksLikeSent`). Without that text (the
   * page was loaded again) only the length can be told. This is the fold's
   * recognition of Galamay's own first message and results; it confirms no send.
   */
  private cutOwn(shown: string, sent: string | null): boolean {
    const k = this.textKey(shown);
    if (sent === null) return k.length >= OWN_TEXT_CUT_MIN_CHARS;
    return this.isStartOf(k, this.textKey(sent)) || looksLikeSent(shown, sent, { cut: true });
  }

  /** Whether the user message `el` on the page shows `typed`: all of it, or (cut) its start. */
  private showsText(el: Element, typed: string): boolean {
    const shown = this.textKey(this.userTextOf(el));
    const want = this.textKey(typed);
    return shown === want || (this.isCut(el) && this.isStartOf(shown, want));
  }

  /** The text of the line elements inside `at`, one per line; none yet is no text yet. */
  private lineTexts(at: Element, sel: string): string {
    try {
      return Array.from(at.querySelectorAll(sel), (l) => l.textContent).join('\n').trim();
    } catch {
      return '';
    }
  }

  private readonly onNavigate = (): void => this.evaluate();

  /**
   * Whether the user pressed a key in the message box since the last send. Without it a page could
   * put `/name` there itself and take any click of the user's for a press on send.
   */
  private keyed = false;

  private readonly onKeyDown = (e: KeyboardEvent): void => {
    if (this.on && !this.keyed && this.trusted(e) && e.target instanceof this.win.Node && this.one(this.spec.composer.selector)?.contains(e.target) === true) this.keyed = true;
    if (!this.on || !this.trusted(e) || e.key !== 'Enter' || e.shiftKey || e.altKey || e.isComposing) return;
    // Where plain Enter is a new line, only Ctrl+Enter (Cmd+Enter) sends.
    if (this.spec.sendKey === 'mod-enter' && !e.ctrlKey && !e.metaKey) return;
    if (!this.onRoute()) return;
    const composer = this.one(this.spec.composer.selector);
    if (!composer || !(e.target instanceof this.win.Node) || !composer.contains(e.target)) return;
    this.userSendIntent(e, composer);
  };

  private readonly onClick = (e: MouseEvent): void => {
    if (!this.on || !this.trusted(e) || !(e.target instanceof this.win.Node) || !this.onRoute()) return;
    const stop = this.stopEl();
    if (stop?.contains(e.target)) {
      this.stoppedByUs = true; // the user stopped the reply; it is not complete
      return;
    }
    if (this.spec.newChatButton && this.anywhere(this.spec.newChatButton).some((b) => b.contains(e.target as Node))) {
      this.gate.newChat();
      this.newConversation();
      return;
    }
    const send = this.sendEl();
    // Galamay's own press is never a send of the user's.
    if (this.pressing || !send?.contains(e.target)) return;
    const composer = this.one(this.spec.composer.selector);
    if (composer) this.userSendIntent(e, composer);
  };

  private pruneIntents(now: number): void {
    const onTheirWay = this.intents.filter((i) => now - i.at <= USER_INTENT_MS || (i.keepUntil !== undefined && now < i.keepUntil)).slice(-20);
    if (onTheirWay.length < this.intents.length) this.latePressed.push(...this.intents.filter((i) => !onTheirWay.includes(i)));
    this.latePressed = this.latePressed.filter((i) => now - Math.max(i.at, i.keepUntil ?? 0) <= LATE_PRESS_MS).slice(-20);
    this.intents = onTheirWay;
  }

  /**
   * The send `text` belongs to although it is no longer on its way: a page on
   * a slow computer drew the message minutes after the press (seen on Qwen:
   * 150 s), together with the reply. Taken only for the last message of the
   * page, reading exactly as sent, in the chat it was pressed in; a chat that
   * had no id then may since be another one, so there only a message that
   * carries Galamay's own instruction block counts.
   */
  private latePress(el: Element, text: string, cut: boolean): Intent | undefined {
    if (this.all(this.spec.userMessage).at(-1) !== el) return undefined;
    const chat = this.chatId();
    const found = this.latePressed.find((i) => (i.block !== null || (i.chatId !== null && i.chatId === chat)) && this.sentBy(i, text, cut) === 'exact');
    if (found !== undefined) this.latePressed = this.latePressed.filter((i) => i !== found);
    return found;
  }

  /**
   * What a send of the user's `userText` in the chat shown now needs, and the
   * record that lets the page's detection report the message once it is seen
   * (`claim`). Both ways of sending as the user go through here: the user's
   * own trusted Enter or click on send (`userSendIntent`) and the app's `say`
   * (`say`), so the instruction block is added by one rule for both.
   * `composed` is the text to put in the composer instead (the block in
   * front), or null when `userText` goes out as it is.
   */
  private planUserSend(typed: string, via: Intent['via']): { intent: Intent; composed: string | null } {
    // A saved prompt called by its name; only in what the user typed, never in what the app says for an agent.
    const userText = via === 'enter' && this.keyed ? expandPrompt(typed, this.prompts) : typed;
    const changed = userText === typed ? null : userText;
    const now = Date.now();
    this.pruneIntents(now);
    const chat = this.chatId();
    const block = this.gate.pending(chat);
    // A message with the block is on its way in this chat: one copy is enough.
    const blockOnItsWay = this.intents.some((i) => i.block !== null && i.chatId === chat);
    if (block === null || blockOnItsWay) {
      const intent: Intent = { at: now, via, chatId: chat, text: userText, sent: userText, block: null };
      this.intents.push(intent);
      return { intent, composed: changed };
    }
    // The exact block is already at the start (the user sends again what Galamay put in): it goes
    // out with this message, so no second copy is put in. Text that only looks like a block does
    // not count, so the real block still goes in front of it.
    if (startsWithBlock(userText, block)) {
      const intent: Intent = { at: now, via, chatId: chat, text: stripInstructions(userText, block), sent: userText, block };
      this.intents.push(intent);
      return { intent, composed: null };
    }
    const composed = composeWithInstructions(block, userText);
    const intent: Intent = { at: now, via, chatId: chat, text: userText, sent: composed, block };
    this.intents.push(intent);
    return { intent, composed };
  }

  /** A trusted send action by the user. Puts the held instruction block in front if needed. */
  private userSendIntent(e: Event, composer: Element): void {
    const userText = this.readComposer(composer);
    // What Galamay typed for the chat before stands in a box that may be another chat's by now: it does not go out
    // there. Once it is known to be the same chat, Galamay presses the button itself.
    if (this.judging !== null && (this.ownText(userText) !== null || this.intents.some((i) => i.waits === true && this.composerHolds(i.sent)))) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return;
    }
    this.sendPressedAt = Date.now();
    if (userText.trim() === '') {
      this.keyed = false;
      return;
    }
    // Galamay's own text waiting in the composer: the page sends it as it is, and it is that send.
    if (this.ownText(userText) !== null) return;
    const { intent, composed } = this.planUserSend(userText, 'enter');
    this.keyed = false;
    if (composed === null) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    // Nothing went out by this press: an id that arrives before Galamay's own is another chat's.
    this.sendPressedAt = 0;
    intent.waits = true;
    const drop = (): void => {
      this.intents = this.intents.filter((i) => i !== intent);
    };
    // When the block cannot go in as text, the user's text is put back and nothing is sent.
    this.typing++;
    const session = this.sessionToken;
    /** The user opened another chat meanwhile: what they wrote stays theirs, without the block, and is not sent there. */
    const giveBack = async (): Promise<void> => {
      const now = this.one(this.spec.composer.selector);
      if (now !== null && (this.composerEmpty() || this.composerHolds(composed))) await this.writeComposer(now, userText);
    };
    void this.writeComposer(composer, composed, session)
      .then(async (written) => {
        if (written === 'moved') {
          await giveBack();
          return false;
        }
        if (written === 'ok') return this.waitFor(() => this.enabled(this.sendEl()), 3000);
        this.hooks.onUserSendFailed?.(written === 'attachment' ? 'pasted_as_attachment' : 'not_inserted');
        return false;
      })
      .then(async (ok) => {
        // The first message of a new chat never waits here: its id comes only after the press.
        await this.judged();
        const btn = this.sendEl();
        const here = this.stays(session);
        if (!ok || !here || !this.composerHolds(composed) || !this.enabled(btn)) {
          drop();
          if (!here && this.composerHolds(composed)) await giveBack();
          return;
        }
        // The block counts as delivered only when the message with it is seen sent (see `userMessage`).
        intent.at = Date.now();
        intent.waits = false;
        this.sendPressedAt = intent.at;
        this.press(btn);
      })
      .finally(() => {
        this.typing--;
        this.maybeHalt();
      });
  }

  /**
   * The app's `say`: types `text` into the message box and sends it as a
   * message the user wrote. It is not Galamay's own text anywhere: no
   * `ownTexts` entry, so the page's detection takes the message as the
   * user's and reports it like one typed by hand, with the instruction block
   * in front where the user's own send would get it (`planUserSend`). While
   * Galamay is not used in this chat nothing is observed, so the block is not
   * added and nothing is reported; the send is confirmed by the message
   * showing on the page.
   *
   * Never over the chat's busy state: while the AI writes, or the message box
   * holds anything (a draft, an attachment), nothing is typed and the answer
   * is `chat_busy` at once. Not held, not retried here.
   *
   * With `to`, only into that conversation: looked at before typing and again
   * right before the press, else `chat_changed` and nothing is sent.
   */
  async say(text: string, to?: Conv, atOnce = false): Promise<SendResult> {
    return this.sendResult(await this.sayNow(text, to, atOnce));
  }

  /**
   * Whether the page shows conversation `to`; one known without an id goes by its session, which stays when it gets
   * one. On a page that is let go the session says nothing: there it must still be without an id.
   */
  private shows(to: Conv): boolean {
    if (to.chatId !== null) return this.chatId() === to.chatId;
    return this.sessionToken === to.session && (this.attached || this.chatId() === null);
  }

  private async sayNow(text: string, to?: Conv, atOnce = false): Promise<SendResult> {
    if (!this.started) return { ok: false, error: 'adapter_stopped' };
    this.evaluate();
    if (to !== undefined && !this.shows(to)) return { ok: false, error: 'chat_changed' };
    if (this.pageFileWaiting()) return { ok: false, error: atOnce ? 'chat_busy' : PAGE_FILE_HELD };
    if (this.typing > 0 || this.judging !== null) return { ok: false, error: 'chat_busy' };
    // A message of the user's is on its way: nothing is typed behind it.
    this.pruneIntents(Date.now());
    if (this.intents.some((i) => i.via === 'enter')) return { ok: false, error: 'chat_busy' };
    const state = this.state();
    if (state === 'busy') return { ok: false, error: 'chat_busy' };
    if (state !== 'ready') return { ok: false, error: `provider_${state}` };
    const max = this.spec.composer.maxChars;
    if (max !== undefined && text.length > max) {
      return { ok: false, error: `The message is ${String(text.length)} characters long; ${this.spec.name} takes at most ${String(max)} in one message. Nothing was typed.` };
    }
    const composer = this.one(this.spec.composer.selector);
    if (!composer) return { ok: false, error: 'composer_not_found' };
    if (this.readComposer(composer).trim() !== '' || this.attachmentShown() || this.filesShown() > 0) return { ok: false, error: 'chat_busy' };
    this.sayChat = this.chatId();
    this.typing++;
    this.unmatched = new Set();
    try {
      return this.sendEnded(await this.saySend(composer, text, to, atOnce));
    } finally {
      this.unmatched = null;
      this.sendWatch = null;
      this.typing--;
      this.maybeHalt();
    }
  }

  private async saySend(composer: Element, text: string, to?: Conv, own = false): Promise<SendResult> {
    // In use: the same plan as the user's own send. Not in use: nothing is observed, nothing planned.
    const planned = this.on ? this.planUserSend(text, 'say') : null;
    this.trace.add(`send start kind=say chars=${text.length} first=${planned !== null && planned.composed !== null}`);
    const intent = planned?.intent ?? null;
    if (own && intent !== null) intent.own = true;
    if (intent !== null) intent.waits = true;
    const typed = planned?.composed ?? text;
    const dropIntent = (): void => {
      if (intent !== null) this.intents = this.intents.filter((i) => i !== intent);
    };
    const session = this.sessionToken;
    const started = Date.now();
    const usersBefore = this.all(this.spec.userMessage).length;
    const idBefore = this.chatId();
    // Seen sent: the page's detection took the intent (in use), or the message shows on the page (not in use).
    const sent = (): boolean => {
      if (intent !== null) return intent.seen === true;
      const users = this.all(this.spec.userMessage);
      const last = users.at(-1);
      // Another chat may hold more messages, and the same words last.
      if (idBefore !== null && this.chatId() !== idBefore) return false;
      return users.length > usersBefore && last !== undefined && this.showsText(last, text);
    };
    /**
     * Typed and pressed but not seen sent: final. In a background tab the site
     * may draw nothing, or not even empty the message box, until the tab is
     * shown: that is told apart (`taken_tab_hidden`), and the message is not
     * typed again. Else the text is taken out of the box again, if it is
     * still there as typed.
     */
    const notSent = async (): Promise<SendResult> => {
      const drawn = this.drewAnother();
      if (!drawn && this.isHidden()) {
        // It may be drawn as late as the tab is shown: known until a while after that (`onVisibility`) as this message.
        if (intent !== null) intent.keepUntil = Number.POSITIVE_INFINITY;
        // Exactly this text still in the box: the site may not have taken the press (a page still loading, seen on Qwen).
        if (this.composerHolds(typed)) this.heldSay = { text: typed, intent, sent, on: this.on, conv: this.conv() };
        return { ok: false, error: TAKEN_TAB_HIDDEN };
      }
      this.keepUnsentSay(text);
      if (this.composerHolds(typed)) await this.clearComposer();
      return { ok: false, error: 'not_sent' };
    };

    const written = await this.writeComposer(composer, typed, session);
    if (written === 'moved') {
      dropIntent();
      return this.left(session);
    }
    if (written !== 'ok') {
      // The text did not arrive as text; the composer was emptied again and nothing went out.
      dropIntent();
      return { ok: false, error: written === 'attachment' ? 'pasted_as_attachment' : 'not_inserted' };
    }
    const canSend = await this.waitFor(() => sent() || this.enabled(this.sendEl()), 3000);
    await this.judged();
    if (sent()) return { ok: true };
    const now = this.one(this.spec.composer.selector);
    if (now === null || normalize(this.readComposer(now)) !== normalize(typed)) {
      if (now !== null && this.readComposer(now).trim() !== '') {
        // The user changed the message box meanwhile: their text is left alone.
        dropIntent();
        return { ok: false, error: 'composer_changed' };
      }
      // The box emptied: the page may be sending it. Only seeing it sent counts.
      this.watchSend(started, intent);
      if (await this.waitFor(sent, 10_000)) return { ok: true };
      return (await this.waitTaken(sent)) ? { ok: true } : notSent();
    }
    if (!this.stays(session) || (to !== undefined && !this.shows(to))) {
      if (!(await this.clearComposer())) this.keepUnsentSay(text);
      dropIntent();
      return { ok: false, error: 'chat_changed' };
    }
    const btn = this.sendEl();
    if (!canSend || !this.enabled(btn)) {
      // Still in the box, it could go out later by the user's own press: it is known as Galamay's then.
      if (!(await this.clearComposer())) this.keepUnsentSay(text);
      dropIntent();
      return { ok: false, error: 'send_button_unavailable' };
    }
    if (intent !== null) intent.at = Date.now();
    this.trace.add('send pressed n=1');
    if (intent !== null) intent.waits = false;
    this.watchSend(started, intent);
    this.press(btn);
    const press = { text: typed, get sent(): boolean { return sent(); } };
    return (await this.pressUntilSent(press, session)) ? { ok: true } : notSent();
  }

  /**
   * The tab is shown again after a `say` that ended as `taken_tab_hidden` with
   * its text still in the message box: the site gets a moment to send it by
   * itself (Z.ai does), then the button is pressed again, as for Galamay's own
   * messages (`sentWhenShown`). Only while the box holds exactly that text, in
   * the same chat, and Galamay is on or off as it was: text that went out
   * empties the box, so nothing is sent twice, and a text the user changed is
   * theirs. Nothing is typed.
   */
  private async finishHeldSay(): Promise<void> {
    const held = this.heldSay;
    this.heldSay = null;
    if (held === null || !this.started || this.typing > 0) return;
    if (held.sent() || held.on !== this.on || !this.shows(held.conv) || !this.composerHolds(held.text)) return;
    this.sayChat = this.chatId();
    this.typing++;
    this.trace.add('say looked at again, tab shown');
    try {
      const done = await this.pressLoop({ text: held.text, get sent(): boolean { return held.sent(); } }, held.conv.session, true);
      // Hidden again before it went out: the next time it is shown.
      if (!done && this.isHidden() && this.composerHolds(held.text)) {
        if (held.intent !== null) held.intent.keepUntil = Number.POSITIVE_INFINITY;
        this.heldSay = held;
      }
    } finally {
      this.typing--;
      this.maybeHalt();
    }
  }

  /**
   * Notes how a send of Galamay's ended, for `unconfirmedSend`: a send seen
   * clears it; one that ended as not sent sets it when a user message that
   * matched nothing appeared meanwhile and is still on the page.
   */
  private sendEnded(r: SendResult): SendResult {
    if (r.ok) this.unconfirmedSend = false;
    else if ((r.error === 'not_sent' || r.error === TAKEN_TAB_HIDDEN) && this.isHidden()) {
      // A site may draw nothing in a background tab: a send not seen is no sign of a page that cannot be read.
      this.setAside('unconfirmed_send');
      this.evaluate();
    } else if (r.error === 'not_sent' && this.drewAnother()) this.unconfirmedSend = true;
    return r;
  }

  /**
   * Records that this block went into the chat shown now, with message `msg`,
   * which reads as `text` on the page and was sent as `sent`.
   */
  private delivered(block: string, msg: MsgRef, text: string, sent: string): void {
    const chat = this.chatId();
    const record = this.gate.markDelivered(chat, block);
    // A chat without an id yet: the record moves to its id only while this message is still on the page.
    if (chat === null) this.newChatMsg = { ...msg, compact: this.textKey(text), sent };
    if (record) this.hooks.onInstructionsDelivered?.(record);
  }

  /** Whether the adapter let the page go; read again after a call that may switch it off (a chat switch does). */
  private detached(): boolean {
    return !this.attached;
  }

  /** Runs after every DOM change: chat switches, new user messages, reply progress, state. */
  evaluate(): void {
    if (!this.started || !this.attached) return;
    this.refreshVariant();
    const chat = this.chatId();
    const switched = chat !== this.lastChatId;
    if (switched) this.chatSwitched(this.lastChatId, chat);
    // The chat opened is one Galamay is not used in ("Only when I ask"): it let the page go.
    if (this.detached()) return;
    const onRoute = this.onRoute();
    if (onRoute !== this.lastOnRoute) {
      this.lastOnRoute = onRoute;
      this.trace.add(`address id=${shortId(chat)}->${shortId(chat)} path=${this.pathWord()}`);
      // The page left the chat pages while an id was being judged: nothing to wait for, as the old judgement would have said.
      if (!onRoute && this.judging !== null) this.judgedOther(this.judging, 'left_route');
      // Without chat ids, leaving the chat pages and coming back is the only sign of another conversation.
      else if (chat === null && !switched) {
        this.gate.newChat();
        this.newConversation();
      }
    }
    if (this.detached()) return;
    // Before the reply is looked at: a finished reply is held while Skip is still to be pressed (see `skipPending`).
    this.watchCard();
    // Off the chat pages of the site nothing is read: only the state is told.
    if (onRoute) {
      this.judgePending();
      this.scanUserMessages();
      this.dropEmptyRestore();
      this.trackReply();
    }
    for (const w of [...this.waiters]) w.check();
    const s = this.state();
    const problems = [...this.problems(), ...this.notes()].join(',');
    if (s !== this.lastState || problems !== this.lastProblems) {
      if (s !== this.lastState) this.trace.add(`state ${this.lastState ?? 'none'}->${s}`);
      this.lastState = s;
      this.lastProblems = problems;
      this.hooks.onState?.(s);
    }
    // Switched off while a message carrying the block was on its way: it may have just been seen.
    if (!this.on) this.maybeHalt();
    this.lookAtHold();
    // Galamay's text the page drew (or drew again) is collapsed soon after.
    this.fold?.schedule();
  }

  private chatSwitched(previous: string | null, next: string | null): void {
    this.lastChatId = next;
    this.trace.add(`address id=${shortId(previous)}->${shortId(next)} path=${this.pathWord()}`);
    // The address changed again while an id was being judged: that judgement ends, and this change is judged on its own.
    if (this.judging !== null) {
      this.trace.add(`chat_judged ended why=address_changed ms=${Date.now() - this.judging.since}`);
      this.takeBack(this.judging);
      this.endJudging();
    }
    // A chat without an id that gets one is the same conversation. When what was sent in it is
    // gone from the page (the page may draw its row again, or the user opened another chat before
    // the id came), it is not judged at once: it is kept, and the page is looked at again for a
    // while (`judgePending`).
    const arrived = previous === null && next !== null;
    const shown = arrived ? this.shownNow() : null;
    // Nothing was sent in it and no send was just pressed: the user opened a saved chat from the new chat page.
    const same = shown !== null && (shown !== 'nothing_sent' || Date.now() - this.sendPressedAt < USER_INTENT_MS);
    const defer = shown === 'followed_gone' || shown === 'send_pending';
    // Why, as one fixed word per branch: the chat is kept only when an id arrived for what was followed.
    const why = shown === null ? (next === null ? 'left_chat' : 'other_chat') : shown === 'nothing_sent' ? 'id_arrived_nothing_sent' : shown === 'send_pending' ? 'id_arrived_send_pending' : shown === 'followed_gone' ? 'id_arrived_judgement_pending' : shown === 'followed_redrawn' ? 'id_arrived_followed_redrawn' : 'id_arrived_followed_shown';
    this.trace.add(`chat_switched kept=${same} why=${why}`);
    // A message seen here again proves it; one that is still to be judged does so later (`judgedSame`).
    const proven = shown === 'followed_shown' || shown === 'followed_redrawn';
    const carried = same && (proven || this.newChatMsg !== null || shown === 'send_pending');
    const targets = defer ? this.trackedTargets() : [];
    const record = this.gate.chatChanged(previous, next, carried);
    this.newChatMsg = null;
    // An id still to be judged is told to nobody (`judgedSame` does).
    if (record && !defer) this.hooks.onInstructionsDelivered?.(record);
    // For the page file the id only says "the same chat" when something was sent in it: a chat opened from the new chat page also gets one.
    if (same) {
      this.hold?.carry();
    }
    if (defer && next !== null) this.startJudging(next, record, targets, carried);
    if (!same) {
      // A different conversation: whatever we were waiting for belongs to the old one.
      const late = this.latePressed.filter((i) => i.block !== null);
      this.resetConversation();
      // But for a message pressed long ago and never drawn: it may be what gave the chat its id, and the block in it tells.
      if (shown === 'nothing_sent') this.latePressed = late;
    } else if (this.expect !== null) {
      // A new chat just got its id: same conversation, persist the expectation under the id.
      const key = chatKey({ chatId: previous, session: this.sessionToken });
      const floor = this.floors.get(key);
      if (floor !== undefined) this.floors.set(chatKey(this.conv()), Math.max(floor, this.floors.get(chatKey(this.conv())) ?? 0));
      if (!defer) this.hooks.onExpect?.(this.expect.turn);
    }
    // An id that is judged first is told when that is done (`judgedSame`, `judgedOther`).
    if (!defer) this.hooks.onChatChanged?.(previous, next, carried);
  }

  /**
   * Whether the messages this page followed in the conversation without an id
   * are still shown. A message the page drew again with another id (a site
   * that makes a new chat's rows again when its address gets the id) counts
   * as shown when it is the last user message and reads the same: it is then
   * followed by that element and id from now on.
   *
   * What is looked for is the text that was sent for the message (its key, and
   * the text itself for the tolerant match), never a re-read of the old
   * element: the page has replaced it, and it may be folded, emptied or read
   * differently now. Only when no sent text is known is the key of the old
   * element's reading used.
   *
   * The answer is the reason too: `nothing_sent` (nothing was followed, so
   * nothing is lost), `send_pending` (nothing was followed yet, but a send was
   * pressed and its row is not drawn: judged as `followed_gone` is), `followed_shown` (a message followed is on the page),
   * `followed_redrawn` (found only as the last message, drawn again with
   * another id) or `followed_gone` (the only one that is not shown).
   */
  private shownNow(): 'nothing_sent' | 'send_pending' | 'followed_shown' | 'followed_redrawn' | 'followed_gone' {
    const tracked: Array<{ ref: MsgRef; sent: Sent; set: (m: MsgRef) => void }> = [];
    const nc = this.newChatMsg;
    if (nc) {
      const sent: Sent = { key: this.textKey(nc.sent), text: nc.sent };
      tracked.push({ ref: nc, sent, set: (m) => (this.newChatMsg = { ...m, compact: nc.compact, sent: nc.sent }) });
    }
    const ex = this.expect;
    if (ex?.ask) {
      const ask = ex.ask;
      const sent: Sent = ex.sent !== null ? { key: this.textKey(ex.sent), text: ex.sent } : { key: this.textKey(this.userTextOf(ask.el)), text: null };
      tracked.push({ ref: ask, sent, set: (m) => (ex.ask = m) });
    }
    // Nothing was seen sent yet. A message pressed or typed that the page has not drawn is on its way: the
    // chat is the one it goes to, and it is kept (the row is claimed when it comes).
    if (tracked.length === 0) {
      if (this.wentOut(Date.now())) return 'send_pending';
      // Nothing is awaited, but something was sent here: it tells the chat as well.
      const last = this.lastSent;
      if (last === null) {
        // Pressed long ago, and drawn together with the id: the block in it tells whose it is.
        const row = this.all(this.spec.userMessage).at(-1);
        const late = row !== undefined && this.latePressed.some((i) => i.block !== null && this.sentBy(i, this.userTextOf(row), this.isCut(row)) === 'exact');
        return late ? 'send_pending' : 'nothing_sent';
      }
      return this.all(this.spec.userMessage).some((u) => this.sameAsSent(u, last)) ? 'followed_shown' : 'followed_gone';
    }
    let shown = false;
    let redrawn = false;
    for (const t of tracked) {
      if (this.findAgain(t.ref, this.spec.userMessage, t.sent.key, t.sent.text) !== null) {
        shown = true;
        continue;
      }
      const last = this.all(this.spec.userMessage).at(-1);
      if (t.ref.id !== null && !t.ref.el.isConnected && t.sent.key !== '' && last !== undefined && this.sameAsSent(last, t.sent)) {
        t.set(this.ref(last));
        redrawn = true;
      }
    }
    return shown ? 'followed_shown' : redrawn ? 'followed_redrawn' : 'followed_gone';
  }

  /**
   * What this page followed in a chat without an id: the message that carried
   * the block, the message that asked for the reply awaited, the last one seen
   * sent, and those on their way. Each as the text that was sent for it (read when it was sent,
   * so a page that empties a row it removes does not take them away).
   */
  private trackedTargets(): Sent[] {
    const out: Sent[] = [];
    const add = (key: string, text: string | null, pending = false): void => {
      if (key === '') return;
      const known = out.find((o) => o.key === key);
      if (known === undefined) out.push({ key, text, ...(pending ? { pending } : {}) });
      else known.text ??= text;
    };
    const nc = this.newChatMsg;
    if (nc) add(this.textKey(nc.sent), nc.sent);
    const ex = this.expect;
    if (ex?.ask) {
      if (ex.sent !== null) add(this.textKey(ex.sent), ex.sent);
      else add(this.textKey(this.userTextOf(ex.ask.el)), null);
    }
    if (this.lastSent) add(this.lastSent.key, this.lastSent.text);
    // Pressed and not drawn yet.
    for (const o of this.ownTexts) if (!o.sent && o.session === this.sessionToken && this.isOut(o, o.text)) add(this.textKey(o.text), o.text, true);
    for (const i of [...this.intents, ...this.latePressed.filter((l) => l.block !== null)]) if (i.chatId === null && this.isOut(i, i.sent)) add(this.textKey(i.sent), i.sent, true);
    return out;
  }

  /** Whether the user message `el` on the page reads as `key` (a `textKey`): all of it, or (cut) its start. Empty text shows nothing. */
  private showsKey(el: Element, key: string): boolean {
    const shown = this.textKey(this.userTextOf(el));
    if (shown === '' || key === '') return false;
    return shown === key || (this.isCut(el) && this.isStartOf(shown, key));
  }

  /** The tolerant rule (`looksLikeSent`) for the user message `el` against the text `sent`. */
  private looksLike(el: Element, sent: string): boolean {
    return this.alike(this.userTextOf(el), sent, this.isCut(el));
  }

  private alike(shown: string, sent: string, cut: boolean): boolean {
    if (!looksLikeSent(shown, sent, { cut })) return false;
    // With the block in front nearly all of it is the block, the same in every chat: what the user wrote must be there
    // too. A cut message does not show it.
    return cut || !sent.trimStart().startsWith(INSTRUCTIONS_START) || endsAlike(shown, sent);
  }

  /**
   * How the user message `el` shows what was sent: by the normal rule
   * (`exact`), by the tolerant one (`alike`, only when the text sent is known),
   * or not at all.
   */
  private showsSent(el: Element, sent: Sent): 'exact' | 'alike' | null {
    if (this.showsKey(el, sent.key)) return 'exact';
    return sent.text !== null && this.looksLike(el, sent.text) ? 'alike' : null;
  }

  /** `showsSent` for a place that needs only a yes: a tolerant yes is noted (`looseMatch`). */
  private sameAsSent(el: Element, sent: Sent): boolean {
    const how = this.showsSent(el, sent);
    if (how === 'alike') this.looseMatch = true;
    return how !== null;
  }

  private startJudging(id: string, record: DeliveryRecord | null, targets: Sent[], carried: boolean): void {
    this.endJudging();
    // The page is also looked at on every change; this is for a page that then goes quiet.
    const timer = setInterval(() => this.evaluate(), JUDGE_EVERY_MS);
    this.judging = { since: Date.now(), targets, id, record, carried, later: [], timer };
  }

  /** The judgement open now; read again after a call that may end it. */
  private openJudging(): Judging | null {
    return this.judging;
  }

  private endJudging(): void {
    if (this.judging !== null) clearInterval(this.judging.timer);
    this.judging = null;
  }

  /**
   * Looks again at an id that arrived while the message sent in the chat was
   * not found. A user message on the page that reads as what was sent (the last
   * one first; by the normal rule, else by the tolerant one) is that message,
   * drawn again: it is followed from now on and the chat is the same
   * conversation. When `ID_JUDGEMENT_MS` have passed and the
   * page shows messages with text and none is it, this is another conversation:
   * what the old judgement did at once is done now. A page showing no message
   * text proves nothing (an id right after Galamay's own send): it is looked at
   * for longer (`ID_BLANK_MS`), and then the conversation is kept. Until the
   * end no send is started or pressed, but for the user's own, no reply is
   * reported, and the id is told to nobody (`told`).
   */
  private judgePending(): void {
    const j = this.judging;
    if (j === null) return;
    const ms = Date.now() - j.since;
    // What the user sent since is in whatever chat this is.
    const users = this.all(this.spec.userMessage).filter((u) => !this.isLater(j, u));
    // By the normal rule first; only when no message shows what was sent, by the tolerant one.
    let found = users.findLast((u) => j.targets.some((t) => this.showsKey(u, t.key)));
    let why = 'text_matched';
    if (found === undefined) {
      found = users.findLast((u) => j.targets.some((t) => t.text !== null && this.looksLike(u, t.text)));
      if (found !== undefined) {
        why = 'text_alike';
        this.looseMatch = true;
      }
    }
    if (found !== undefined) {
      const row = found;
      if (!j.targets.some((t) => t.pending === true && this.showsSent(row, t) !== null)) this.adoptAsk(row);
      this.judgedSame(j, why);
      return;
    }
    if (ms < ID_JUDGEMENT_MS) return;
    if (users.some((u) => this.userTextOf(u) !== '')) {
      this.judgedOther(j, null);
      return;
    }
    if (ms >= ID_BLANK_MS) this.judgedSame(j, 'nothing_to_compare');
  }

  /** The judgement of an id ended with the same conversation: from now on it is told by its id. */
  private judgedSame(j: Judging, why: string): void {
    this.endJudging();
    this.trace.add(`chat_judged same why=${why} ms=${Date.now() - j.since}`);
    if (j.record !== null) this.hooks.onInstructionsDelivered?.(j.record);
    if (this.expect !== null) this.hooks.onExpect?.(this.expect.turn);
    // The message found is the proof; an empty page is none.
    this.hooks.onChatChanged?.(null, j.id, j.carried || why !== 'nothing_to_compare');
    this.takeLater(j);
  }

  /** Whether `el` is a message the user sent since the id arrived (the page may have drawn it again). */
  private isLater(j: Judging, el: Element): boolean {
    return j.later.some((l) => l.el === el || (!l.el.isConnected && this.sentBy(l.intent, this.userTextOf(el), this.isCut(el)) === 'exact'));
  }

  /** The chat is known now: the messages the user sent meanwhile are taken in, as messages of that chat. */
  private takeLater(j: Judging): void {
    for (const { el, intent } of j.later) {
      if (!this.on) return;
      const row = el.isConnected ? el : this.all(this.spec.userMessage).findLast((u) => this.sentBy(intent, this.userTextOf(u), this.isCut(u)) === 'exact');
      this.intents.push(intent);
      if (row !== undefined) this.userMessage(row);
    }
  }

  /** The record that the block went into the chat being judged is taken back: it went into another one, or nobody will know. It was told to nobody yet. */
  private takeBack(j: Judging): void {
    if (j.record === null) return;
    this.gate.forget(j.id);
  }

  /**
   * The user sent `el` while an id is judged. The chat it was pressed in is the
   * one shown, so it proves nothing about the one before. Messages beside it
   * that are none of those sent there do: this is another conversation, and
   * what follows belongs to it. With none beside it, it waits for the end of
   * the judgement (`later`).
   */
  private judgeAtSend(j: Judging, el: Element): void {
    const others = this.all(this.spec.userMessage).filter((u) => u !== el && this.userTextOf(u) !== '');
    if (others.length === 0 || others.some((u) => j.targets.some((t) => this.showsSent(u, t) !== null))) return;
    this.judgedOther(j, null);
  }

  /**
   * The judgement of an id ended with another conversation (`why` null: the
   * time ran out), or ended because the page left the chat pages (`why` words
   * it): the conversation is let go as the old judgement did at once, with the
   * reply awaited dropped, and the delivery record moved to the new id taken
   * back: a block sent twice does less harm than a chat left without one.
   */
  private judgedOther(j: Judging, why: string | null): void {
    this.endJudging();
    const ms = Date.now() - j.since;
    this.trace.add(why === null ? `chat_judged other ms=${ms}` : `chat_judged ended why=${why} ms=${ms}`);
    this.takeBack(j);
    this.resetConversation();
    this.hooks.onChatChanged?.(null, this.chatId(), false);
    this.takeLater(j);
  }

  /** The user message drawn again: followed from now on, in place of the element it replaces. */
  private adoptAsk(el: Element): void {
    const ref = this.ref(el);
    if (this.expect?.ask) this.expect.ask = ref;
    // The record of the message just sent (the newest) follows it too.
    const last = this.asks.at(-1);
    if (last !== undefined && !last.ask.el.isConnected) last.ask = ref;
    this.markSeen(el);
  }

  /**
   * The element of `m` on the page now: itself, its id, or (without ids) a
   * message with the same text (`text`, a key). Where the text sent is known
   * (`sent`) and no message has that key, a message that looks like it by the
   * tolerant rule counts (`looksLikeSent`); that is noted as `looseMatch`.
   * Of several with the same text it is the newest.
   */
  private findAgain(m: MsgRef, sel: string, text?: string, sent: string | null = null): Element | null {
    if (m.el.isConnected && this.matches(m.el, sel)) return m.el;
    const all = this.all(sel);
    if (m.id !== null) return all.find((e) => this.msgId(e) === m.id) ?? null;
    if (text === undefined || text === '') return null;
    const exact = all.findLast((e) => this.textKey(this.userTextOf(e)) === text);
    if (exact !== undefined || sent === null) return exact ?? null;
    const alike = all.findLast((e) => this.looksLike(e, sent));
    if (alike !== undefined) this.looseMatch = true;
    return alike ?? null;
  }

  private matches(el: Element, sel: string): boolean {
    try {
      return el.matches(sel);
    } catch {
      return false;
    }
  }

  /** The provider's id of a message, when the spec names the attribute that holds it. */
  private msgId(el: Element): string | null {
    if (!this.spec.messageId) return null;
    const at = this.spec.messageIdFrom ? this.within(el, this.spec.messageIdFrom) : el;
    const v = at?.getAttribute(this.spec.messageId) ?? null;
    if (v === null || v === '' || v.length > 256) return null;
    // An id the site gives for a moment before the real one is no id.
    return this.tempIdRe?.test(v) ? null : v;
  }

  private ref(el: Element): MsgRef {
    return { el, id: this.msgId(el) };
  }

  /**
   * The reply awaited is let go (the caller clears `expect` right after):
   * noted as a reply not reported, `dropWhy`, and the expectation cleared,
   * `why`. Nothing is noted when no reply was awaited.
   */
  private noteCleared(why: string, dropWhy: string): void {
    const e = this.expect;
    if (e === null) return;
    this.trace.add(`reply_dropped turn=${e.turn} why=${dropWhy}`);
    this.trace.add(`expect cleared why=${why}`);
  }

  /** Forgets the reply being followed: it belongs to a conversation the page no longer shows. */
  private resetConversation(): void {
    this.refreshVariant(true);
    this.sessionToken = newSession();
    this.trace.add(`reset_conversation users=${this.all(this.spec.userMessage).length} replies=${this.all(this.spec.assistantMessage).length} session=${shortId(this.sessionToken)}`);
    this.noteCleared('reset', 'chat_changed');
    this.expect = null;
    this.current = null;
    // A real change of conversation: nothing sent here is looked for any more, and no judgement is open.
    if (this.judging !== null) this.takeBack(this.judging);
    this.endJudging();
    this.lastSent = null;
    this.recheckSeen = null;
    this.stalled = false;
    this.newChatMsg = null;
    this.intents = [];
    this.latePressed = [];
    this.late = [];
    this.clearStall();
    this.clearSettle();
    // What was seen belongs to the conversation left: row keys and words come again in the next one.
    this.seenKeys.clear();
    this.seenTexts.clear();
    this.markAllSeen();
    this.hold?.another();
  }

  /** The user (or `newChat`) started a new chat. Without a chat id in the address, only this tells conversations apart. */
  private newConversation(): void {
    this.resetConversation();
    const id = this.chatId();
    this.hooks.onChatChanged?.(id, id, false);
  }

  private assistantsBefore(el: Element): number {
    let n = 0;
    for (const a of this.assistants()) {
      if (a.compareDocumentPosition(el) & 4 /* el follows a */) n++;
    }
    return n;
  }

  private isSeen(el: Element): boolean {
    if (this.seenUsers.has(el)) return true;
    const id = this.msgId(el);
    if (id !== null && this.seenIds.has(id)) return true;
    const key = this.rowKey(el);
    return key !== null && this.seenKeys.has(key);
  }

  /** The site's list key of a row (`rowKey`), when the spec names the attribute: opaque, only compared. */
  private rowKey(el: Element): string | null {
    const name = this.spec.rowKey;
    if (!name) return null;
    const v = el.getAttribute(name);
    return v === null || v === '' || v.length > 256 ? null : v;
  }

  private markSeen(el: Element): void {
    if (!this.seenUsers.has(el)) {
      // First time this element is seen: what it says is remembered, so the same row drawn again is history.
      const text = this.textKey(this.userTextOf(el));
      if (text !== '') this.remember(this.seenTexts, text);
    }
    this.seenUsers.add(el);
    const key = this.rowKey(el);
    if (key !== null) this.remember(this.seenKeys, key);
    const id = this.msgId(el);
    if (id === null || this.seenIds.has(id)) return;
    this.seenIds.add(id);
    keepNewest(this.seenIds, SEEN_IDS_MAX);
  }

  /** Adds to a set of what was seen; the oldest goes when it is full. */
  private remember(set: Set<string>, value: string): void {
    if (set.has(value)) return;
    set.add(value);
    keepNewest(set, SEEN_IDS_MAX);
  }

  /** Everything shown now is history. */
  private markAllSeen(): void {
    for (const u of this.all(this.spec.userMessage)) this.markSeen(u);
  }

  /**
   * User messages that are new: a row below the last row already seen whose
   * element, key and text were not seen before. History the page loads above,
   * or draws again (a virtual list takes older rows out of the page and puts
   * them back as new elements), is never new. Neither the number of rows on
   * the page nor the place of a row decides anything: with no seen row left
   * on the page, every row is looked at the same way, one by one.
   */
  private scanUserMessages(): void {
    const users = this.all(this.spec.userMessage);
    let anchor = -1;
    for (let i = users.length - 1; i >= 0; i--) {
      const u = users[i];
      if (u && this.isSeen(u)) {
        anchor = i;
        break;
      }
    }
    // A new message the page has not filled in yet is looked at again once it has text.
    const fresh: Element[] = [];
    const unfilled = new Set<Element>();
    for (const u of users.slice(anchor + 1)) {
      const text = this.userTextOf(u);
      if (text === '') unfilled.add(u);
      else {
        if (this.drawnAgain(u, text, users)) this.trace.add('user_again why=text');
        else fresh.push(u);
      }
    }
    for (const u of users) if (!unfilled.has(u)) this.markSeen(u);
    // One not filled in yet stays looked at for a while even once a later message is seen.
    if (unfilled.size > 0 && this.onItsWay(Date.now())) for (const u of unfilled) this.watchLate(u, '');
    if (this.unmatched !== null) for (const u of unfilled) this.unmatched.add(u);
    for (const u of fresh) this.userMessage(u);
    this.recheckLate();
  }

  /**
   * Whether an unseen element is a row the page took out and drew again,
   * told by its words: it reads as a message already seen, and is not the
   * last row while a send is on its way, which is where the page puts a
   * message sent again with the same words. A row with a list key is never
   * told this way: a seen key makes a row seen (`isSeen`), so the key of an
   * unseen one is new, and so is its message.
   */
  private drawnAgain(el: Element, text: string, users: readonly Element[]): boolean {
    if (this.rowKey(el) !== null || !this.seenTexts.has(this.textKey(text))) return false;
    return !(this.onItsWay(Date.now()) && users.at(-1) === el);
  }

  /** A message that is new on the page: Galamay's own text, the user's, or neither (history). */
  private userMessage(el: Element): void {
    const text = this.userTextOf(el);
    // own: Galamay's own text; pending: a send is on its way and the claim below decides; false: nothing is on its way.
    const own = this.ownDrawn(text, this.isCut(el)) !== null ? 'true' : this.onItsWay(Date.now()) ? 'pending' : 'false';
    const known = this.late.some((l) => l.el === el) ? 'known' : 'new';
    this.trace.add(`user_seen n=${this.all(this.spec.userMessage).length} el=${known} id=${shortId(this.msgId(el))} own=${own} turn=${this.turnFor(el)}`);
    if (this.claim(el, text)) return;
    this.unmatched?.add(el);
    // Neither, as it reads now. While a send is on its way, the page may still be filling it in.
    if (this.onItsWay(Date.now())) this.watchLate(el, text);
  }

  /**
   * Takes a message on the page as Galamay's own text or as the message the
   * user sent. Returns false when it is neither (history rendered by the page).
   *
   * By the normal rule first; only when that fails, by a tolerant one (see
   * `ownAlike`, `sentBy`). The trace says which: `match=exact` or
   * `match=alike`, and a tolerant match sets `looseMatch` (the site draws the
   * user's text another way than the spec reads it).
   */
  private claim(el: Element, text: string, late = false): boolean {
    const cut = this.isCut(el);
    // While an id is judged, a row that reads like a text still waiting in the message box is history of the chat shown.
    const out = (o: { readonly waits?: boolean }, sent: string): boolean => this.judging === null || this.isOut(o, sent);
    const drawn = this.ownDrawn(text, cut);
    if (drawn !== null && out(drawn.own, drawn.own.text)) {
      const { own, match } = drawn;
      this.unwatchLate(el);
      this.seenSent(el);
      // Galamay's own text went out (by the send button, the user's Enter, or later by hand):
      // that send, never a user message.
      own.sent = true;
      this.notNewRows.add(el);
      this.ownTexts.splice(this.ownTexts.indexOf(own), 1);
      this.fold?.note(el, own.text);
      const turn = this.nextTurn(el);
      this.trace.add(`user_claimed how=${late ? 'late' : 'send'} turn=${turn} match=${match}`);
      this.noteMatch(match);
      if (this.awaitReply(turn, el, 'send', own.text)) this.hooks.onExpect?.(turn);
      return true;
    }
    this.pruneIntents(Date.now());
    let match: 'exact' | 'alike' = 'exact';
    const intents = this.intents.filter((i) => out(i, i.sent));
    let intent = intents.find((i) => this.sentBy(i, text, cut) === 'exact');
    if (intent === undefined) {
      intent = intents.find((i) => this.sentBy(i, text, cut) === 'alike');
      match = 'alike';
    }
    if (intent === undefined) {
      intent = this.latePress(el, text, cut);
      match = 'exact';
    }
    if (intent === undefined) return false;
    if (this.judging !== null && intent.at > this.judging.since) {
      this.judgeAtSend(this.judging, el);
      const open = this.openJudging();
      if (open !== null) {
        const taken = intent;
        this.unwatchLate(el);
        this.unmatched?.delete(el);
        this.intents = this.intents.filter((i) => i !== taken);
        open.later.push({ el, intent });
        return true;
      }
    }
    this.unwatchLate(el);
    this.seenSent(el);
    intent.seen = true;
    this.intents = this.intents.filter((i) => i !== intent);
    // What a `say` left in the box, sent later: Galamay's words, not the user's writing.
    if (this.takeUnsentSay(intent.text)) intent.own = true;
    if (this.hold !== null) {
      if (intent.own !== true && this.hold.sent(intent)) this.endHold();
      else this.notNewRows.add(el);
    }
    if (intent.block !== null) {
      this.delivered(intent.block, this.ref(el), text, intent.sent);
      this.fold?.note(el, intent.sent);
    }
    const turn = this.nextTurn(el);
    this.trace.add(`user_claimed how=${late ? 'late' : intent.via} turn=${turn} match=${match}`);
    this.noteMatch(match);
    const awaited = this.awaitReply(turn, el, intent.via, intent.sent);
    // What the user typed, as typed: the page may draw it otherwise (and the block with it).
    this.trace.add(`user_reported turn=${turn}`);
    if (intent.own === true) this.hooks.onUserMessage?.(intent.text, turn, true);
    else this.hooks.onUserMessage?.(intent.text, turn);
    // The reply awaited is still that of the newer message.
    if (!awaited && this.expect !== null) this.hooks.onExpect?.(this.expect.turn);
    return true;
  }

  /**
   * Takes the reply to `el` as the one to come. False when a newer message,
   * further down, already awaits its own: the page filled in the row of `el` late.
   */
  private awaitReply(turn: number, el: Element, by: 'send' | 'say' | 'enter', sent: string): boolean {
    // It was sent before an id that is still judged arrived (one sent since waits, see `claim`), and it is on the
    // page: this is the same chat. That may take a newer message, which waited for the judgement.
    if (this.judging !== null) this.judgedSame(this.judging, 'message_claimed');
    const ask = this.expect?.ask ?? null;
    const newer = ask === null ? null : this.findAgain(ask, this.spec.userMessage, this.textKey(this.userTextOf(ask.el)));
    if (newer !== null && (el.compareDocumentPosition(newer) & 4) !== 0) {
      this.trace.add(`user_overtaken turn=${turn}`);
      return false;
    }
    this.noteSent(sent, turn);
    this.startExpecting(turn, el, by, sent);
    return true;
  }

  /** A send was confirmed by the tolerant rule: the site has drifted from what the spec reads. */
  private noteMatch(match: 'exact' | 'alike'): void {
    if (match === 'alike') this.looseMatch = true;
  }

  /**
   * A message was taken as a send (ours or the user's): remembered as the last
   * one, for the recheck, by the text that was sent for it (not by how the page
   * shows it).
   */
  private noteSent(sent: string, turn: number): void {
    const key = this.textKey(sent);
    this.lastSent = { key, text: sent, turn, at: Date.now(), reported: false };
    this.recheckSeen = null;
  }

  /** The reply for `turn` was dealt with (reported, or found to be history or reported before): the recheck has nothing to look for. */
  private sentDone(turn: number): void {
    if (this.lastSent?.turn === turn) this.lastSent.reported = true;
  }

  /**
   * A new message was drawn that is not the one being sent. While the tab is in
   * the background a row with no text yet says nothing: a site may put the row
   * of the sent message there and fill it in when the tab is shown (Qwen).
   */
  private drewAnother(): boolean {
    const hidden = this.isHidden();
    return this.unmatched !== null && [...this.unmatched].some((el) => el.isConnected && !(hidden && this.userTextOf(el) === ''));
  }

  /** A message on the page was taken as a send: it is no longer unmatched, and the site's messages are known to be read right. */
  private seenSent(el: Element): void {
    this.unmatched?.delete(el);
    this.unconfirmedSend = false;
  }

  /** Whether a text of Galamay's or a send of the user is waiting to be seen on the page. */
  private onItsWay(now: number): boolean {
    this.pruneIntents(now);
    return this.intents.length > 0 || this.ownTexts.some((o) => !o.sent && o.until >= now);
  }

  /** Whether a text put in the message box has left it, or its button was pressed: what still waits there was sent to no chat. */
  private isOut(o: { readonly waits?: boolean }, text: string): boolean {
    return o.waits !== true || !this.composerHolds(text);
  }

  /** `onItsWay` for what has gone out, not for what is only typed: only that can have given the chat its id. */
  private wentOut(now: number): boolean {
    this.pruneIntents(now);
    return this.intents.some((i) => this.isOut(i, i.sent)) || this.ownTexts.some((o) => !o.sent && o.until >= now && this.isOut(o, o.text));
  }

  /**
   * A new message that matched nothing while a send was on its way: the page
   * may still be filling it in (a turn drawn first with only its menu icon,
   * its text a moment later). It is looked at again whenever its text
   * changes, for `LATE_TEXT_MS` after it appeared, and then left as history.
   */
  private watchLate(el: Element, text: string): void {
    const key = this.textKey(text);
    const cut = this.isCut(el);
    const known = this.late.find((l) => l.el === el);
    if (known !== undefined) {
      known.key = key;
      known.cut = cut;
      return;
    }
    this.late.push({ el, at: Date.now(), key, cut });
    if (this.late.length > LATE_MAX) this.late.shift();
  }

  private unwatchLate(el: Element): void {
    this.late = this.late.filter((l) => l.el !== el);
  }

  private recheckLate(): void {
    if (this.late.length === 0) return;
    const now = Date.now();
    this.late = this.late.filter((l) => l.el.isConnected && now - l.at <= LATE_TEXT_MS);
    for (const l of [...this.late]) {
      const text = this.userTextOf(l.el);
      const key = this.textKey(text);
      // The site's "show more" control may come a moment after the text: that changes how the text is read.
      const cut = this.isCut(l.el);
      if (text === '' || (key === l.key && cut === l.cut)) continue;
      l.key = key;
      l.cut = cut;
      if (this.claim(l.el, text, true)) this.markSeen(l.el);
    }
  }

  /**
   * Whether a message on the page is the one `intent` sent: `exact` when it
   * reads the same by the normal rule (white space may differ; nothing else
   * may), `alike` when only a tolerant rule takes it, else null. `cut`: the
   * page shows only the start of the message (see `isCut`), which then counts
   * (exact) when it is the start of what was sent, at least
   * `OWN_TEXT_CUT_MIN_CHARS` long. The tolerant rules: the block in front,
   * drawn by the page its own way (the start marker, and what the user typed at
   * the end), and `looksLikeSent` (src/shared/own-text.ts).
   */
  private sentBy(intent: Intent, shown: string, cut = false): 'exact' | 'alike' | null {
    const c = this.textKey(shown);
    const whole = this.textKey(intent.sent);
    if (c === whole) return 'exact';
    if (cut && this.isStartOf(c, whole)) return 'exact';
    if (intent.block !== null && c.startsWith(this.textKey(INSTRUCTIONS_START)) && c.endsWith(this.textKey(intent.text))) return 'alike';
    return this.alike(shown, intent.sent, cut) ? 'alike' : null;
  }

  /**
   * The turn of the reply to message `el`: above every turn used in this
   * conversation and above the replies shown before it. Fixed now; history
   * loaded later changes nothing.
   */
  private nextTurn(el: Element): number {
    const turn = this.turnFor(el);
    this.floors.set(chatKey(this.conv()), turn);
    return turn;
  }

  /** The turn `nextTurn` would give `el`, without using it. */
  private turnFor(el: Element): number {
    const key = chatKey(this.conv());
    const floor = Math.max(this.floors.get(key) ?? 0, this.reported.get(key) ?? 0, this.expect?.turn ?? 0);
    return Math.max(floor, this.assistantsBefore(el)) + 1;
  }

  /** `by`: Galamay's own send, the app's `say`, the user's Enter or click on send (for the trace). `sent`: the text sent for `ask`. */
  private startExpecting(turn: number, ask: Element, by: 'send' | 'say' | 'enter', sent: string): void {
    // A reply still awaited is let go for this one.
    this.noteCleared('superseded', 'superseded');
    this.trace.add(`expect set turn=${turn} by=${by}`);
    this.expect = { turn, live: true, ask: this.ref(ask), again: false, sent };
    this.olderUsers = new WeakSet(this.all(this.spec.userMessage).filter((u) => u !== ask));
    this.asks.push({ key: chatKey(this.conv()), turn, ask: this.ref(ask), compact: this.textKey(this.userTextOf(ask)) });
    if (this.asks.length > 200) this.asks.shift();
    this.current = null;
    this.stoppedByUs = false;
    this.stalled = false;
    this.clearSettle();
    this.armStall();
  }

  /** The reply's text (see `readReply` in extract.ts). */
  /** A reply still being written: the one followed now, or the last one while the site writes. */
  private replyBusy(el: Element): boolean {
    if (this.current?.reply?.el === el) return true;
    return this.generating() && this.assistants().at(-1) === el;
  }

  private readReply(el: Element): string {
    return readReply(el, this.spec);
  }

  /** The reply's finished marker: on or inside the reply, or inside the turn wrapper the spec names. */
  private doneMarker(el: Element): boolean {
    return this.doneMarkerAt(el) !== null;
  }

  /**
   * Where the finished marker of the reply `el` was found: `reply` (on or
   * inside the element followed) or `turn` (inside the turn wrapper the spec
   * names, outside the element). Never anywhere else on the page: a marker of
   * an earlier reply does not count for this one. An element the page has
   * taken out of the page shows no marker.
   */
  private doneMarkerAt(el: Element): 'reply' | 'turn' | null {
    const sel = this.spec.replyDone;
    if (!sel || !el.isConnected) return null;
    if (this.within(el, sel) !== null) return 'reply';
    if (!this.spec.replyDoneScope) return null;
    let scope: Element | null;
    try {
      scope = el.closest(this.spec.replyDoneScope);
    } catch {
      scope = null;
    }
    return scope !== null && this.within(scope, sel) !== null ? 'turn' : null;
  }

  /**
   * A code box of the reply with no code in it (white space only), or none
   * of the code elements the spec names: the site draws the box first and
   * fills it a moment later.
   */
  private emptyCodeBox(el: Element): boolean {
    const rule = this.spec.codeBlock;
    let boxes: Element[];
    try {
      boxes = [...(rule ? el.querySelectorAll(rule.block) : []), ...el.querySelectorAll('pre')];
    } catch {
      return false;
    }
    // A block that can never be read is not waited for: `finish` says so instead.
    return boxes.some((box) => !codeLost(box, rule) && (readCodeBox(box, rule)?.code ?? '').trim() === '');
  }

  /** Whether the reply holds a code block whose code could not be read whole. */
  private unreadCode(el: Element): boolean {
    if (this.spec.codeBlock?.redrawn === undefined) return false;
    let found = false;
    readReply(el, this.spec, () => {
      found = true;
    });
    return found;
  }

  /**
   * Whether the finished reply `el` may be reported now. Not while it holds a
   * code box with no code in it, and not while its text changed (after the
   * page looked finished) within the last `REPLY_SETTLE_MS`; for at most `EMPTY_BLOCK_WAIT_MS` since the first
   * hold. While held, the quiet timer is armed to read the page again (the
   * observer reads it on every change too). Not at all while the chat's id is
   * being judged: the reply may be one of another chat.
   */
  private reportable(cur: NonNullable<ChatAdapter['current']>, el: Element): boolean {
    // The site asks which of two versions is better and Galamay is about to answer: the version read may be the one dropped.
    // The timer of the card looks at the page again when the wait is over.
    if (this.skipPending()) {
      if (!this.cardHoldNoted) {
        this.cardHoldNoted = true;
        this.trace.add('reply_held why=site_card');
      }
      return false;
    }
    if (this.judging !== null) {
      this.lookAgainIn(JUDGE_EVERY_MS);
      return false;
    }
    const now = Date.now();
    // A reply with no text at all is not finished either: some sites show their end marker first and draw the words after it.
    const words = this.readReply(el).trim();
    const blank = words === '';
    // The same words as the last reply reported here: perhaps an earlier reply shown for a moment in the place of the new one.
    const last = this.lastReply.get(chatKey(this.conv()));
    const same = !blank && last !== undefined && last.turn !== cur.turn && last.text.trim() === words && now - (cur.heldAt ?? now) < SAME_REPLY_WAIT_MS;
    const empty = blank || this.emptyCodeBox(el);
    // Only a change of the text after the page looked finished holds the report: what was written before is done.
    // A site with `settleAfterDone` already waits its own `settleMs` of quiet after every change of the text.
    const quiet = cur.lateChangeAt === null || this.spec.settleAfterDone === true ? REPLY_SETTLE_MS : now - cur.lateChangeAt;
    if (!empty && !same && quiet >= REPLY_SETTLE_MS) return true;
    if (cur.heldAt === null) {
      cur.heldAt = now;
      this.trace.add(`reply_held why=${empty ? 'empty_block' : same ? 'same_as_last' : 'changing'}`);
    }
    // A hidden tab is not drawn by some sites, so the wait does not run out while nobody can see the page.
    if (empty && this.isHidden()) cur.heldAt = now;
    const left = EMPTY_BLOCK_WAIT_MS - (now - cur.heldAt);
    if (left <= 0) return true;
    const wait = empty
      ? Math.min(EMPTY_BLOCK_LOOK_MS, left)
      : same
        ? Math.min(Math.max(50, SAME_REPLY_WAIT_MS - (now - cur.heldAt)), left)
        : Math.min(REPLY_SETTLE_MS - quiet, left);
    this.lookAgainIn(wait);
    return false;
  }

  /** Arms the quiet timer for a finished reply that is held, if it is not armed yet. */
  private lookAgainIn(ms: number): void {
    this.settleTimer ??= setTimeout(() => {
      this.settleTimer = null;
      this.settleDue = true;
      this.evaluate();
    }, ms);
  }

  /**
   * The page writes a reply nobody asked for here: no message of Galamay or
   * of the user went out for it. The user regenerated a reply, edited a
   * message (the page drops the messages after it and answers the edit), or
   * continued a cut-off reply. It replaces the reply of an earlier turn: the
   * turn of the first message seen asking that is no longer on the page (an
   * edit), else the last turn reported in this conversation (a regenerated
   * or continued reply). It never gets a new turn.
   */
  private replyAgain(): void {
    if (!this.generating()) return;
    const now = Date.now();
    // A message of Galamay or of the user is on its way: the reply is for it.
    if (this.ownTexts.some((o) => !o.sent && o.until === Number.POSITIVE_INFINITY)) return;
    this.pruneIntents(now);
    if (this.intents.length > 0) return;
    const key = chatKey(this.conv());
    const users = this.all(this.spec.userMessage);
    // A message the page no longer shows counts as edited away only when no later message of this chat is still shown:
    // a list that takes older rows out of the page (a virtual list) drops the oldest first.
    const mine = this.asks.filter((a) => a.key === key);
    const gone = mine.filter((a) => this.findAgain(a.ask, this.spec.userMessage, a.compact) === null && !mine.some((b) => b.turn > a.turn && this.findAgain(b.ask, this.spec.userMessage, b.compact) !== null));
    const turn = gone.length > 0 ? Math.min(...gone.map((a) => a.turn)) : this.reported.get(key);
    const last = users.at(-1);
    if (turn === undefined || last === undefined) {
      // No reply of this conversation went to Galamay: this one is nobody's. Noted once while it is written.
      if (!this.noExpectNoted) {
        this.noExpectNoted = true;
        this.trace.add('reply_dropped turn=0 why=no_expect');
      }
      return;
    }
    this.trace.add(`expect set turn=${turn} by=user`);
    this.expect = { turn, live: true, ask: this.ref(last), again: true, sent: null };
    this.current = null;
    this.stoppedByUs = false;
    this.stalled = false;
    this.clearSettle();
    this.armStall();
  }

  private trackReply(): void {
    if (this.expect === null) this.replyAgain();
    if (this.expect === null) return;
    const turn = this.expect.turn;
    const key = chatKey(this.conv());
    if (!this.expect.again && (this.reported.get(key) ?? 0) >= turn) {
      this.noteCleared('already_reported', 'already_reported');
      this.expect = null;
      this.current = null;
      this.sentDone(turn);
      this.clearStall();
      return;
    }
    const generating = this.generating();
    // A reply written again counts only once it is seen in progress (without its finished
    // marker): a page that only shows its stop button for a moment writes nothing new.
    if (!this.current) {
      this.current = { turn, text: '', sawGenerating: false, watched: this.expect.live && !this.expect.again, reply: null, traced: false, idSeen: null, markerNoted: false, heldAt: null, finishedSeen: false, lateChangeAt: null, frozen: 0 };
    }
    const el = this.replyElement(this.current);
    if (generating) {
      this.current.sawGenerating = true;
      if (!this.expect.again) this.current.watched = true;
    }
    if (!el) return; // the reply has not started yet
    // While the chat's id is still being judged, a reply not seen written is not the awaited one:
    // it may be the last reply of another chat that was opened. A reply seen in progress is ours.
    if (this.judging !== null && !this.current.sawGenerating) return;
    const text = this.readReply(el);
    if (text !== this.current.text) {
      this.current.text = text;
      if (this.current.finishedSeen) this.current.lateChangeAt = Date.now();
      this.clearSettle();
      this.unstall();
      this.hooks.onStream?.(turn, text);
    }
    const markerAt = this.doneMarkerAt(el);
    const marker = markerAt !== null;
    if (marker && !generating) keepWholeCode(el, this.spec.codeBlock);
    const history = !generating && !this.current.watched && (marker || (!this.spec.replyDone && text.length > 0));
    if (!this.current.traced) this.noteReplySeen(this.current, el, turn, history);
    if (history) {
      // First seen already finished: it was on the page before (for example
      // rendered again after a reload), not a reply we watched arrive.
      if ((this.reported.get(key) ?? 0) < turn) this.reported.set(key, turn);
      this.noteCleared('history', 'history');
      this.expect = null;
      this.current = null;
      this.sentDone(turn);
      this.stalled = false;
      this.clearStall();
      this.clearSettle();
      return;
    }
    if (!marker) this.current.watched = true;
    if (markerAt !== null && !this.current.markerNoted) {
      this.current.markerNoted = true;
      this.trace.add(`done_marker turn=${turn} chars=${text.length} in=${markerAt}`);
    }
    if (generating) {
      // Quiet time counts only once the page stopped writing.
      this.current.finishedSeen = false;
      this.current.lateChangeAt = null;
      // A hold of an earlier look (the same words as the last reply, or a box with no code) is over: the page writes again.
      this.current.heldAt = null;
      this.clearSettle();
      return;
    }
    this.current.finishedSeen = true;
    if (this.spec.drawsOnlyShown === true && this.isHidden()) {
      this.clearSettle();
      this.setAside('reply');
      return;
    }

    const afterMarker = this.spec.settleAfterDone === true && this.spec.replyDone !== undefined;
    if (marker && !afterMarker) {
      if (this.reportable(this.current, el)) this.finish(el, turn, text);
      return;
    }
    // With `settleAfterDone` the marker must be there, and then the text must stay quiet.
    const mayFinish = text.length > 0 && (afterMarker ? marker : this.current.sawGenerating || !this.spec.replyDone);
    if (!mayFinish) return;
    if (this.settleDue) {
      if (this.reportable(this.current, el)) this.finish(el, turn, text);
      return;
    }
    if (this.settleTimer === null) {
      this.trace.add(`settle_wait ms=${this.spec.settleMs}`);
      const due = Date.now() + this.spec.settleMs;
      const cur = this.current;
      this.settleTimer = setTimeout(() => {
        this.settleTimer = null;
        // A timer that comes late in a tab that is shown: the page was frozen and drew nothing, which is not the same as quiet.
        const frozen = !this.isHidden() && Date.now() - due > FROZEN_MS && cur.frozen < FROZEN_TIMES;
        if (frozen) {
          cur.frozen++;
          this.trace.add(`settle_again why=page_frozen ms=${Date.now() - due}`);
        }
        this.settleDue = !frozen;
        this.evaluate();
      }, this.spec.settleMs);
    }
  }

  /**
   * The safety net, every `RECHECK_MS`: a finished reply that sits on the page
   * after the message last sent, and was never reported, is reported now,
   * whatever the reason it was missed (an id judged late, a page that drew the
   * reply again, an expectation lost).
   *
   * It does nothing unless Galamay is in use here, the last message sent
   * (`lastSent`) was not reported and is at least `RECHECK_AFTER_MS` old, the
   * page is not writing, no send is under way, no judgement of an id is open,
   * the last user message on the page is that message (it shows the text that
   * was sent for it, by the normal rule or else the tolerant one, never a
   * re-read of an element the page has replaced), and the last reply after
   * it is finished (the marker, where the spec has one), has text, no code box
   * without code (for `EMPTY_BLOCK_WAIT_MS`), and read the same on two rechecks in a row. A reply before that message, or any reply
   * when the last user message is someone else's, is never taken.
   *
   * The reply goes out through `finish`, as one that ended the normal way, and
   * only when the turn was not reported before: the reply can never go twice.
   */
  private recheck(): void {
    const sent = this.lastSent;
    if (!this.started || !this.attached || !this.on || sent === null || sent.reported || !this.onRoute()) {
      this.recheckSeen = null;
      return;
    }
    if (this.generating() || this.typing > 0 || this.judging !== null || this.undrawn()) {
      this.recheckSeen = null;
      return;
    }
    // The last user message must be the one sent: compared with what was sent, not with a re-read of an old element.
    const lastUser = this.all(this.spec.userMessage).at(-1);
    if (lastUser === undefined || !this.sameAsSent(lastUser, { key: sent.key, text: sent.text })) {
      this.recheckSeen = null;
      return;
    }
    const after = this.assistants().filter((a) => (lastUser.compareDocumentPosition(a) & 4) !== 0);
    const el = after.at(-1);
    if (el === undefined || (this.spec.replyDone !== undefined && !this.doneMarker(el))) {
      this.recheckSeen = null;
      return;
    }
    if (this.spec.replyDone !== undefined) keepWholeCode(el, this.spec.codeBlock);
    const text = this.readReply(el);
    if (text === '') {
      this.recheckSeen = null;
      return;
    }
    // A code box with no code in it is filled a moment later: the normal path holds the reply for it, and so does this one.
    if (this.emptyCodeBox(el) && Date.now() - sent.at < EMPTY_BLOCK_WAIT_MS) {
      this.recheckSeen = null;
      return;
    }
    const before = this.recheckSeen;
    this.recheckSeen = { el, text };
    const steady = before !== null && before.el === el && before.text === text;
    if (!steady || Date.now() - sent.at < RECHECK_AFTER_MS) return;
    // The site's "which reply is better" card is about to be answered by Galamay: the reply waits (see `reportable`).
    if (this.skipPending()) return;
    const key = chatKey(this.conv());
    if ((this.reported.get(key) ?? 0) >= sent.turn) {
      this.trace.add('recheck skip why=already_reported');
      sent.reported = true;
      return;
    }
    // Another reply is awaited (a regenerated one): it is not touched.
    if (this.expect !== null && this.expect.turn !== sent.turn) return;
    const why = this.expect === null ? 'no_expect' : (this.current?.reply ?? null) === null ? 'not_followed' : 'other';
    this.trace.add(`reply_recovered turn=${sent.turn} chars=${text.length} why=${why}`);
    this.recheckSeen = null;
    this.finish(el, sent.turn, text);
  }

  /**
   * The element of the reply awaited: the one already followed (found again
   * by its id when the page drew it anew), else the first assistant message
   * after the message that asked for it and before the next user message.
   */
  private replyElement(cur: NonNullable<ChatAdapter['current']>): Element | null {
    if (cur.reply !== null) {
      const again = this.findAgain(cur.reply, this.spec.assistantMessage);
      // A version the page now keeps out of sight (the other tab of a two-version reply) is not followed.
      if (again !== null && !this.notShown(again)) {
        // The reply followed is another element, or its id changed.
        if (cur.traced) {
          const id = this.msgId(again);
          if (again !== cur.reply.el || id !== cur.idSeen) {
            this.trace.add(`reply_id_changed ${shortId(cur.idSeen)}->${shortId(id)}`);
            cur.idSeen = id;
          }
        }
        cur.reply.el = again;
        return again;
      }
      // The element followed is on the page but no longer a reply: the page marked it as
      // something else after it appeared (a thought turn). Its text is not the reply's.
      if (cur.reply.el.isConnected && (!this.matches(cur.reply.el, this.spec.assistantMessage) || this.notShown(cur.reply.el))) {
        cur.reply = null;
        cur.text = '';
      }
    }
    const ask = this.askElement(cur.turn);
    if (ask === null) return null;
    const follows = (a: Element, b: Element): boolean => (a.compareDocumentPosition(b) & 4) !== 0;
    const next = this.all(this.spec.userMessage).find((u) => follows(ask, u));
    const el = this.assistants().find((a) => follows(ask, a) && (next === undefined || follows(a, next)) && !this.toldBefore(a, cur.turn)) ?? null;
    if (el !== null) {
      const ref = this.ref(el);
      // The element followed was let go or is gone, and this one takes its place.
      if (cur.traced && (cur.reply === null || cur.reply.el !== el)) {
        this.trace.add(`reply_id_changed ${shortId(cur.idSeen)}->${shortId(ref.id)}`);
        this.trace.add(`reply_followed turn=${cur.turn}`);
        cur.idSeen = ref.id;
      }
      cur.reply = ref;
    }
    return el;
  }

  /** The reply element is handled for the first time: noted with how many replies the page shows, whether it is history, and (if not) that it is followed. */
  private noteReplySeen(cur: NonNullable<ChatAdapter['current']>, el: Element, turn: number, history: boolean): void {
    cur.traced = true;
    cur.idSeen = this.msgId(el);
    const known = this.repliesSeen.has(el) ? 'known' : 'new';
    this.repliesSeen.add(el);
    this.trace.add(`reply_seen n=${this.assistants().length} el=${known} id=${shortId(cur.idSeen)} turn=${turn} history=${history}`);
    if (!history) this.trace.add(`reply_followed turn=${turn}`);
  }

  /** Whether `a` is the reply reported for an earlier turn, unchanged. */
  private toldBefore(a: Element, turn: number): boolean {
    const told = this.repliesTold.get(a);
    return told !== undefined && told.turn < turn && told.text === this.readReply(a);
  }

  /**
   * The message that asked for the reply awaited; after a reload (not seen
   * asked), the newest user message. Null while the page has taken it out: a
   * page may draw the newest exchange again as new elements a moment later
   * (ChatGPT, 2026-12-25), and the message before it has a reply of its own.
   */
  private askElement(turn: number): Element | null {
    const last = this.all(this.spec.userMessage).at(-1) ?? null;
    const ask = this.expect?.ask ?? null;
    if (ask === null || last === null) return last;
    const key = this.textKey(this.userTextOf(ask.el));
    // Without ids, of several with the same words the newest is meant: an older one, drawn again, was followed while it was out.
    const newest = ask.id === null && !this.olderUsers.has(last) && this.textKey(this.userTextOf(last)) === key;
    const again = newest ? last : this.findAgain(ask, this.spec.userMessage, key);
    if (again !== null && !this.olderUsers.has(again)) {
      ask.el = again;
      return again;
    }
    return this.isOlder(last, key, turn) ? null : last;
  }

  /** Whether `el` is a message from before the one awaited (`key`, its text, and `turn`): on the page then, or one of those sent before, drawn again. */
  private isOlder(el: Element, key: string, turn: number): boolean {
    if (this.olderUsers.has(el)) return true;
    const text = this.textKey(this.userTextOf(el));
    const chat = chatKey(this.conv());
    return text !== key && this.asks.some((a) => a.key === chat && a.turn < turn && a.compact === text);
  }

  private finish(el: Element, turn: number, text: string): void {
    const sel = this.spec.replyCutOff;
    let cut = false;
    if (sel) {
      try {
        cut = el.matches(sel) || el.querySelector(sel) !== null;
      } catch {
        cut = false;
      }
    }
    const complete = !cut && !this.stoppedByUs;
    const unread = this.unreadCode(el);
    const key = chatKey(this.conv());
    const again = this.expect?.again === true;
    const heldAt = this.current?.heldAt ?? null;
    const waited = heldAt === null ? 0 : Math.max(0, Date.now() - heldAt);
    if ((this.reported.get(key) ?? 0) < turn) this.reported.set(key, turn);
    if ((this.floors.get(key) ?? 0) < turn) this.floors.set(key, turn);
    this.sentDone(turn);
    this.trace.add('expect cleared why=reported');
    this.expect = null;
    this.current = null;
    this.stoppedByUs = false;
    this.stalled = false;
    this.clearStall();
    this.clearSettle();
    // Half a tool call must not run, and the rest of the reply is not passed on as if it were all.
    if (unread) {
      this.trace.add(`reply_dropped turn=${turn} why=unread_code`);
      this.hooks.onUnreadCode?.(turn);
      return;
    }
    const before = this.lastReply.get(key);
    this.lastReply.set(key, { turn, text });
    this.repliesTold.set(el, { turn, text });
    if (again && before?.turn === turn && before.text === text) {
      this.trace.add(`reply_dropped turn=${turn} why=same_text_again`);
      return;
    }
    this.trace.add(`reply_reported turn=${turn} chars=${text.length} complete=${complete} waited=${waited}`);
    this.hooks.onDone?.(again ? { turn, text, complete, again } : { turn, text, complete });
  }

  private unstall(): void {
    if (this.stalled) this.stalled = false;
    this.armStall();
  }

  private armStall(): void {
    this.clearStall();
    this.stallTimer = setTimeout(() => {
      this.stallTimer = null;
      if (this.expect === null) return;
      if (this.isHidden()) {
        // A site draws nothing in a background tab: not a reply that stopped. Its wait starts again when the tab is shown.
        this.setAside('stall');
        this.evaluate();
        return;
      }
      this.stalled = true;
      this.evaluate();
    }, this.spec.stallMs);
  }

  private clearStall(): void {
    if (this.stallTimer !== null) clearTimeout(this.stallTimer);
    this.stallTimer = null;
  }

  private clearSettle(): void {
    if (this.settleTimer !== null) clearTimeout(this.settleTimer);
    this.settleTimer = null;
    this.settleDue = false;
  }
}
