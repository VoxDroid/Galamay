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
import { ATTACHMENTS_MAX } from '../shared/protocol.ts';
import type { AdapterState } from '../shared/protocol.ts';
import { specRegExp, type Insertion, type ProviderSpec } from '../providers/spec.ts';
import { readCodeBox, readEditable, readReply, toPlainText } from './extract.ts';
import { Fold } from './fold.ts';
import type { MarkUrls } from './mark.ts';
import { orderedChecks, PROBE_MESSAGES_MIN_CHARS, type PageReading } from '../shared/probe.ts';
import {
  InstructionGate,
  composeWithInstructions,
  startsWithBlock,
  stripInstructions,
  type DeliveryRecord,
} from './instructions.ts';
import { INSTRUCTIONS_START, SWITCHED_OFF, chatKey, newSession, type Conv, type PageNote, type PageProblem } from '../shared/internal.ts';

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
  onUserMessage?(text: string, turn: number): void;
  /** Text sent by `send()` went out; a reply for `turn` is expected. */
  onExpect?(turn: number): void;
  onStream?(turn: number, text: string): void;
  onDone?(reply: Reply): void;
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

export type SendResult = { ok: true } | { ok: false; error: string };

/** How long a trusted send action (Enter or a click on send) counts as the reason for a new user message. */
const USER_INTENT_MS = 15_000;
/** How long text Galamay typed but could not see sent is still recognised as its own when it goes out later. */
const OWN_KEEP_MS = 30 * 60_000;
/** A press of the send button the page did not act on is repeated after this long, up to `SEND_PRESSES` presses. */
const SEND_REPRESS_MS = 2500;
const SEND_PRESSES = 3;
/** Message ids remembered as seen, per page. */
const SEEN_IDS_MAX = 5000;
/** How long a new user message that matched nothing is looked at again when its text changes (see `watchLate`). */
const LATE_TEXT_MS = 5000;
/** At most this many such messages are watched at once. */
const LATE_MAX = 20;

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

/**
 * Whether `shown` (the letters of a message as a markdown page drew it, its
 * own words such as a code box header left out) is `typed` with only some
 * letters dropped: the same first letters (up to 64, a third of the text at
 * most), the same last 12, at least half of the letters, and nothing that
 * is not in `typed`, in the same order. Markdown only ever drops letters (a
 * fence tag, a link's address, an entity's name). Too short a text is never
 * matched this way.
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

/** How a text put into the composer came out. */
type WriteResult = 'ok' | 'not_inserted' | 'attachment';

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
  text: string;
  sent: boolean;
  until: number;
}

/**
 * A trusted send action of the user and what it sends: `text` is what the
 * user typed, `sent` what went to the page (with the instruction block in
 * front when `block` is set). Matched to the message that appears for it.
 */
interface Intent {
  at: number;
  chatId: string | null;
  text: string;
  sent: string;
  block: string | null;
}

/** A message element, and the provider's id for it when the spec names one. */
interface MsgRef {
  el: Element;
  id: string | null;
}

export class ChatAdapter {
  readonly spec: ProviderSpec;
  readonly gate = new InstructionGate();
  private readonly win: Window & typeof globalThis;
  private readonly doc: Document;
  private readonly hooks: AdapterHooks;
  private readonly chatRe: RegExp | null;
  private readonly pathsRe: RegExp | null;
  private readonly stopTextRe: RegExp | null;
  private readonly tempIdRe: RegExp | null;
  private readonly userStripRe: RegExp | null;
  private readonly captchaUrlRe: RegExp | null;
  private readonly signedOutUrlRe: RegExp | null;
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
  /** Collapses Galamay's own text in the chat into a chip (display only; see fold.ts). */
  private readonly fold: Fold | null;
  /** The user's setting: collapse Galamay's own text. */
  private collapse = true;
  private lastState: AdapterState | null = null;
  private lastProblems = '';
  /** Whether the page shown last was one of the site's chat pages (`paths`). */
  private lastOnRoute = true;
  private lastChatId: string | null = null;
  /** User messages already seen: never new again, wherever the page puts them. */
  private readonly seenUsers = new WeakSet<Element>();
  private readonly seenIds = new Set<string>();
  /** How many user messages the last scan found (only used when no seen message is left on the page). */
  private lastUserCount = 0;
  private intents: Intent[] = [];
  private readonly ownTexts: OwnText[] = [];
  /** New user messages that matched nothing yet while a send was on its way (see `watchLate`). */
  private late: Array<{ el: Element; at: number; key: string }> = [];
  /**
   * The reply awaited. `live` is true when this page saw the message that
   * asked for it; false when it was restored after a reload, in which case
   * only a reply seen in progress counts (see `current.watched`). `ask` is
   * that message, when this page saw it.
   */
  private expect: { turn: number; live: boolean; ask: MsgRef | null; again: boolean } | null = null;
  /** Conversation key -> the last reply reported in it: a reply written again with the same text is not news. */
  private readonly lastReply = new Map<string, { turn: number; text: string }>();
  /** Messages this page saw ask for a reply, with their turns (newest last, bounded). */
  private asks: Array<{ key: string; turn: number; ask: MsgRef; compact: string }> = [];
  private readonly reported = new Map<string, number>();
  /** Conversation key -> highest turn used in it: a new turn is always above it. */
  private readonly floors = new Map<string, number>();
  /** The message that carried the instruction block in a chat without an id yet. */
  private newChatMsg: (MsgRef & { compact: string }) | null = null;
  /**
   * The reply being followed. `watched` starts true for a live expectation
   * and turns true once the reply is seen in progress (the stop button, or
   * the reply without its finished marker). A reply for a restored
   * expectation that is first seen already finished was on the page before
   * this page load, and is not reported. `reply` is the element followed.
   */
  private current: { turn: number; text: string; sawGenerating: boolean; watched: boolean; reply: MsgRef | null } | null = null;
  /** Random token for this page load and conversation; renewed when a new chat starts. */
  private sessionToken = newSession();
  private stoppedByUs = false;
  private stalled = false;
  private stallTimer: ReturnType<typeof setTimeout> | null = null;
  private settleTimer: ReturnType<typeof setTimeout> | null = null;
  private settleDue = false;
  private sendChain: Promise<unknown> = Promise.resolve();
  private readonly waiters = new Set<{ check: () => void; cancel: () => void }>();

  constructor(spec: ProviderSpec, win: Window & typeof globalThis, hooks: AdapterHooks = {}, opts: AdapterOptions = {}) {
    this.trusted = opts.isTrusted ?? ((e) => e.isTrusted);
    this.attachTimes = opts.attachTimes ?? ATTACH_TIMES;
    this.spec = spec;
    this.win = win;
    this.doc = win.document;
    this.hooks = hooks;
    this.chatRe = specRegExp(spec.chatIdPattern);
    this.pathsRe = specRegExp(spec.paths);
    this.stopTextRe = specRegExp(spec.stopText);
    this.tempIdRe = specRegExp(spec.messageIdTemporary);
    this.userStripRe = specRegExp(spec.userText?.strip);
    this.captchaUrlRe = specRegExp(spec.states.captchaUrl);
    this.signedOutUrlRe = specRegExp(spec.states.signedOutUrl);
    // The chip reads a message exactly as everything else here does.
    this.fold = spec.fold
      ? new Fold(
          win,
          spec,
          {
            text: (el) => this.userTextOf(el),
            line: (el) => toPlainText(el, spec.userText?.ignore),
            code: (box) => readCodeBox(box, spec.codeBlock),
            busy: (el) => this.replyBusy(el),
          },
          { markUrls: opts.markUrls },
        )
      : null;
  }

  // ---- lifecycle ---------------------------------------------------------

  start(): void {
    if (this.started) return;
    this.started = true;
    this.lastChatId = this.chatId();
    this.lastOnRoute = this.onRoute();
    if (this.on) this.attach();
  }

  dispose(): void {
    this.detach();
    this.clearStall();
    this.clearSettle();
    this.clearHalt();
    for (const w of [...this.waiters]) w.cancel();
    this.started = false;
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
    if (this.attached) return;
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
  }

  private detach(): void {
    this.observer?.disconnect();
    this.observer = null;
    this.win.removeEventListener('keydown', this.onKeyDown, true);
    this.win.removeEventListener('click', this.onClick, true);
    this.win.removeEventListener('popstate', this.onNavigate);
    this.win.removeEventListener('hashchange', this.onNavigate);
    this.attached = false;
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
    this.expect = null;
    this.current = null;
    this.stalled = false;
    this.intents = [];
    this.late = [];
    // The state without the reply awaited, so the app does not hold a message for a page that is off.
    this.lastState = this.state();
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
      this.expect = null;
      this.current = null;
    }
    if (this.expect === null && init.expect !== null && init.expect.key === key) {
      if ((this.reported.get(key) ?? 0) < init.expect.turn) {
        this.expect = { turn: init.expect.turn, live: false, ask: null, again: false };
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

  holdInstructions(text: string): boolean {
    return this.gate.hold(text);
  }

  // ---- queries -------------------------------------------------------------

  /** The conversation this page shows now. */
  conv(): Conv {
    return { chatId: this.chatId(), session: this.sessionToken };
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
    if (this.captchaUrlRe?.test(loc) || (s.captcha && this.visible(this.one(s.captcha)))) return 'captcha';
    if (this.signedOutUrlRe?.test(loc) || (s.signedOut && this.visible(this.one(s.signedOut)))) return 'signed_out';
    if (s.messageCap && this.visible(this.one(s.messageCap))) return 'message_cap';
    if (this.stalled || (s.needsUser && this.visible(this.one(s.needsUser)))) return 'needs_user';
    if (s.error && this.visible(this.one(s.error))) return 'error';
    // Health check: without the parts it works with, the adapter cannot work.
    if (this.problems().length > 0) return 'error';
    if (this.generating() || this.expect !== null) return 'busy';
    return 'ready';
  }

  /**
   * What keeps Galamay from working on this page, by name, for the side
   * panel: not a chat page of the site, a design of the site it does not
   * support, or a part it works with that is not found (the site changed).
   * The message list counts only where a conversation is shown: a new chat
   * page may have none until the first message.
   */
  problems(): PageProblem[] {
    if (!this.onRoute()) return ['off_route'];
    const unsupported = this.spec.states.unsupported;
    if (unsupported && this.visible(this.one(unsupported))) return ['design'];
    const out: PageProblem[] = [];
    if (!this.one(this.spec.composer.selector)) out.push('composer');
    if (!this.one(this.spec.messageList) && (this.chatId() !== null || this.expect !== null)) out.push('messages');
    return out;
  }

  /** What the user should know about the page while Galamay works on it: the site's web search is on. */
  notes(): PageNote[] {
    const ws = this.spec.webSearchOn;
    if (ws === undefined || !this.onRoute()) return [];
    const text = specRegExp(ws.text, 'i');
    const on = this.all(ws.selector).some((el) => this.visible(el) && (text === null || text.test(el.textContent)));
    return on ? ['web_search'] : [];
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
    };
  }

  // ---- actions -------------------------------------------------------------

  /**
   * Types `text` into the composer and sends it. Calls run one after another.
   * `key` names the send (task and seq) the text belongs to.
   */
  send(text: string, key: string | null = null, files: readonly File[] = []): Promise<SendResult> {
    const run = this.sendChain.then(() => this.sendNow(text, key, files));
    this.sendChain = run.catch(() => undefined);
    return run;
  }

  /** Presses the provider's stop button if a reply is being written. */
  stop(): boolean {
    if (!this.on) return false;
    const btn = this.stopEl();
    if (!(btn instanceof this.win.HTMLElement)) return false;
    this.stoppedByUs = true;
    btn.click();
    return true;
  }

  /** Starts a new chat with the provider's own button. */
  newChat(): boolean {
    if (!this.on || !this.spec.newChatButton) return false;
    const btn = this.one(this.spec.newChatButton);
    if (!(btn instanceof this.win.HTMLElement) || !this.visible(btn)) return false;
    btn.click();
    this.gate.newChat();
    this.newConversation();
    this.evaluate();
    return true;
  }

  // ---- internals -----------------------------------------------------------

  private one(sel: string): Element | null {
    try {
      return this.doc.querySelector(sel);
    } catch {
      return null;
    }
  }

  private all(sel: string): Element[] {
    try {
      return Array.from(this.doc.querySelectorAll(sel));
    } catch {
      return [];
    }
  }

  private within(root: Element, sel: string): Element | null {
    try {
      return root.matches(sel) ? root : root.querySelector(sel);
    } catch {
      return null;
    }
  }

  private visible(el: Element | null): boolean {
    if (!el || !el.isConnected) return false;
    if (el.closest('[hidden]') || el.closest('[aria-hidden="true"]')) return false;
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
    return this.stopEl() !== null;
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
    const sel = this.spec.composer.attachment;
    return sel === undefined ? 0 : this.all(sel).filter((el) => this.visible(el)).length;
  }

  /** How many attachments the files Galamay attached to this send account for (see `attachmentShown`). */
  private attachBase = 0;

  /** Removes attachments the site made of inserted text, with the site's own remove control. */
  private async removeAttachments(): Promise<void> {
    const sel = this.spec.composer.attachmentRemove;
    if (sel === undefined) return;
    for (const btn of this.all(sel).slice(0, 5)) {
      if (btn instanceof this.win.HTMLElement) btn.click();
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
    if (!Reflect.set(proto, 'value', text, el)) el.value = text;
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
   * sends) and nothing is sent.
   */
  private async writeComposer(el: Element, text: string): Promise<WriteResult> {
    const before = this.readComposer(el);
    const result = await this.tryWays(el, text);
    if (result === 'ok') return result;
    if (before.trim() !== '' && !this.composerHolds(before)) {
      // What the user had typed goes back, if any way takes it.
      const now = this.one(this.spec.composer.selector);
      if (now !== null) await this.tryWays(now, before);
    }
    return result;
  }

  private async tryWays(el: Element, text: string): Promise<WriteResult> {
    const start = this.readComposer(el);
    for (const way of this.insertions(el)) {
      if (!this.fits(way, text)) continue;
      const target = this.one(this.spec.composer.selector) ?? el;
      await this.insertBy(way, target, text);
      if (this.attachmentShown()) {
        await this.removeAttachments();
        await this.clearComposer();
        return 'attachment';
      }
      if (this.composerHolds(text)) return 'ok';
      // Not in as text. Anything this way left behind goes before the next way is tried.
      const now = this.one(this.spec.composer.selector);
      if (now !== null && normalize(this.readComposer(now)) !== normalize(start) && !(await this.clearComposer())) break;
    }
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
      let done = false;
      const finish = (v: boolean): void => {
        if (done) return;
        done = true;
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
  private async sendNow(text: string, key: string | null, files: readonly File[]): Promise<SendResult> {
    if (!this.started) return { ok: false, error: 'adapter_stopped' };
    if (!this.on) return { ok: false, error: this.offError };
    this.typing++;
    try {
      return await this.typeAndSend(text, key, files);
    } finally {
      this.attachBase = 0;
      this.typing--;
      this.maybeHalt();
    }
  }

  /** Files the site shows as taken into the composer (`attach.added`). */
  private filesShown(): number {
    const a = this.spec.attach;
    return a === 'generic' ? 0 : this.all(a.added).filter((el) => this.visible(el)).length;
  }

  /**
   * Puts `files` into the composer: the site's recorded way first, if it has
   * one, then the generic chain (src/content/attach.ts). Returns null when
   * every file was taken, or the words for why not; whatever a failed way
   * added is taken out again, so nothing goes out with a later message.
   */
  private async attachFiles(composer: Element, files: readonly File[]): Promise<string | null> {
    const a = this.spec.attach;
    this.attachedRemove = null;
    const tried: string[] = [];
    if (a !== 'generic' && typeof this.win.DataTransfer === 'function') {
      const refusedShown = (): boolean => a.refused !== undefined && this.all(a.refused).some((el) => this.visible(el));
      for (const way of a.via) {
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
        tried.push(`the recorded ${WAY_WORDS[way]}`);
        const taken = await this.waitFor(() => refused() || this.filesShown() >= before + files.length, a.waitMs ?? 15_000);
        if (taken && !refused()) {
          this.attachedRemove = () => this.removeFiles();
          return null;
        }
        const wasRefused = refused();
        await this.removeFiles();
        if (wasRefused) return ATTACH_WORDS.refused(this.spec.name, 'the site showed its refusal');
      }
    }
    // The generic chain: the site's file input, a paste, a drop, each once.
    const out = await attachGeneric(
      {
        win: this.win,
        composer: () => this.one(this.spec.composer.selector),
        readComposer: () => {
          const el = this.one(this.spec.composer.selector);
          return el === null ? '' : this.readComposer(el);
        },
        clearComposer: () => this.clearComposer(),
        visible: (el) => this.visible(el),
      },
      files,
      this.attachTimes,
    );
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
    if (a === 'generic' || a.remove === undefined) return;
    for (const btn of this.all(a.remove).slice(0, 2 * ATTACHMENTS_MAX)) {
      if (btn instanceof this.win.HTMLElement) btn.click();
    }
    await this.waitFor(() => this.filesShown() === 0, 1000);
  }

  private async typeAndSend(text: string, key: string | null, files: readonly File[]): Promise<SendResult> {
    const state = this.state();
    if (state !== 'ready') return { ok: false, error: `provider_${state}` };
    const max = this.spec.composer.maxChars;
    if (max !== undefined && text.length > max) {
      // Nothing is typed: the site would cut the text or refuse it.
      return { ok: false, error: `The message is ${String(text.length)} characters long; ${this.spec.name} takes at most ${String(max)} in one message. Nothing was typed.` };
    }
    const composer = this.one(this.spec.composer.selector);
    if (!composer) return { ok: false, error: 'composer_not_found' };
    // An attachment waiting in the composer would go out with the text.
    if (this.readComposer(composer).trim() !== '' || this.attachmentShown() || this.filesShown() > 0) return { ok: false, error: 'composer_not_empty' };
    if (files.length > 0) {
      // Files first: if any one is not taken, nothing is typed and nothing goes out.
      const why = await this.attachFiles(composer, files);
      if (why !== null) return { ok: false, error: why };
      // From here on the files' own cards are expected; only more of them mean the text became one.
      this.attachBase = this.attachmentCount();
      const r = await this.typeOwn(composer, text, key, true);
      if (!r.ok) await this.attachedRemove?.();
      this.attachedRemove = null;
      return r;
    }
    return this.typeOwn(composer, text, key);
  }

  private async typeOwn(composer: Element, text: string, key: string | null, withFiles = false): Promise<SendResult> {

    // From here on the text is Galamay's own, whichever way it goes out.
    const own: OwnText = { key, text, sent: false, until: Number.POSITIVE_INFINITY };
    this.keepOwn(own);
    const forget = (): void => {
      const i = this.ownTexts.indexOf(own);
      if (i >= 0) this.ownTexts.splice(i, 1);
    };
    /** Typed, but not seen sent: final, never typed again; still recognised if it goes out later. */
    const notSent = (): SendResult => {
      own.until = Date.now() + OWN_KEEP_MS;
      return { ok: false, error: 'not_sent' };
    };

    // Read through a function: the page may mark it sent while this waits, which narrowing does not see.
    const isSent = (): boolean => own.sent;
    const written = await this.writeComposer(composer, text);
    if (isSent()) return { ok: true };
    if (written !== 'ok') {
      // The text did not arrive as text; the composer was emptied again and nothing went out.
      forget();
      return { ok: false, error: written === 'attachment' ? 'pasted_as_attachment' : 'not_inserted' };
    }
    // With files, the send button may stay off while they upload.
    const canSend = await this.waitFor(() => isSent() || this.enabled(this.sendEl()), withFiles ? UPLOAD_WAIT_MS : 3000);
    // Sent meanwhile (the user pressed Enter on it): that is this send, and it went out once.
    if (isSent()) return { ok: true };
    const now = this.one(this.spec.composer.selector);
    const holds = now !== null && normalize(this.readComposer(now)) === normalize(text);
    if (!holds) {
      if (now !== null && this.readComposer(now).trim() !== '') {
        // The user changed the composer meanwhile: leave their text alone. Nothing of ours goes out as it was typed.
        forget();
        return { ok: false, error: 'composer_changed' };
      }
      // The composer emptied: the page may be sending it. Only seeing it sent counts.
      return (await this.waitFor(() => own.sent, 10_000)) ? { ok: true } : notSent();
    }
    const btn = this.sendEl();
    if (!canSend || !this.enabled(btn)) {
      await this.clearComposer();
      forget();
      return { ok: false, error: 'send_button_unavailable' };
    }
    btn.click();
    return (await this.pressUntilSent(own)) ? { ok: true } : notSent();
  }

  /**
   * Waits up to 10 s for `own` to be seen sent after its send button was
   * pressed. A page can take the press without sending (seen on Gemini: the
   * text stayed in the composer with the send button on): while the composer
   * still reads exactly that text, no reply is being written and the button is
   * on, the button is pressed again, at most `SEND_PRESSES` times in all. Text
   * that went out empties the composer, so a press never sends twice.
   */
  private async pressUntilSent(own: { readonly text: string; readonly sent: boolean }): Promise<boolean> {
    const end = Date.now() + 10_000;
    for (let press = 1; ; press++) {
      const wait = Math.min(SEND_REPRESS_MS, end - Date.now());
      if (await this.waitFor(() => own.sent, Math.max(0, wait))) return true;
      if (Date.now() >= end) return own.sent;
      const btn = this.sendEl();
      if (press >= SEND_PRESSES || !this.composerHolds(own.text) || this.generating() || !this.enabled(btn)) {
        return this.waitFor(() => own.sent, Math.max(0, end - Date.now()));
      }
      btn.click();
    }
  }

  /** The chat is free for a message of Galamay's: no reply being written, nothing in the message box, nothing being typed. */
  isFree(): boolean {
    return this.on && this.typing === 0 && this.state() === 'ready' && this.composerEmpty() && !this.attachmentShown() && this.filesShown() === 0;
  }

  /**
   * "Send now" from the side panel: Galamay's own text that was typed but not
   * seen sent, still exactly in the composer, is sent with the send button.
   * False when the composer holds anything else, or nothing of Galamay's.
   */
  sendTyped(): boolean {
    if (!this.on || this.typing > 0 || this.generating()) return false;
    const now = Date.now();
    const own = this.ownTexts.filter((o) => !o.sent && o.until >= now).at(-1);
    const btn = this.sendEl();
    if (own === undefined || !this.composerHolds(own.text) || !this.enabled(btn)) return false;
    btn.click();
    return true;
  }

  /** Remembers text Galamay typed; old entries that were never seen sent are let go. */
  private keepOwn(own: OwnText): void {
    const now = Date.now();
    for (let i = this.ownTexts.length - 1; i >= 0; i--) {
      if ((this.ownTexts[i]?.until ?? 0) < now) this.ownTexts.splice(i, 1);
    }
    this.ownTexts.push(own);
    if (this.ownTexts.length > 20) this.ownTexts.shift();
  }

  /**
   * Galamay's own text that has not been seen sent yet and reads exactly as
   * `text`. For a message drawn on the page (`drawn`) on a site that draws
   * sent messages as markdown, the send in progress also counts when the
   * message has the same first and last letters and about the same length:
   * such a page drops what markdown hides (the tag of a code fence, the
   * address of a link) and may add words of its own inside (the header of a
   * code box), so an exact match fails for text with markdown in it. Only the
   * one send in progress is matched that way, never an older text that was
   * not seen sent.
   */
  private ownText(text: string, drawn = false): OwnText | null {
    const n = normalize(text);
    const c = this.textKey(text);
    const now = Date.now();
    const exact = this.ownTexts.find((o) => !o.sent && o.until >= now && (normalize(o.text) === n || this.textKey(o.text) === c));
    if (exact !== undefined || !drawn || this.spec.ownTextMatch !== 'letters') return exact ?? null;
    const inFlight = this.ownTexts.filter((o) => !o.sent && o.until === Number.POSITIVE_INFINITY).at(-1);
    return inFlight !== undefined && sameOutline(lettersOnly(inFlight.text), lettersOnly(text)) ? inFlight : null;
  }

  /**
   * What is compared when a page draws a sent message its own way: the text
   * without white space, or only its letters and digits where the spec says
   * the site draws user messages as markdown. A text without any letter or
   * digit is compared without white space in either case.
   */
  private textKey(s: string): string {
    if (this.spec.ownTextMatch === 'letters') {
      const k = lettersOnly(s);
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
    const t = u.lines ? this.lineTexts(at, u.lines) : u.breaks ? readEditable(at) : toPlainText(at, u.ignore);
    return (this.userStripRe ? t.replace(this.userStripRe, '') : t).trim();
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

  private readonly onKeyDown = (e: KeyboardEvent): void => {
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
    if (this.spec.newChatButton && this.one(this.spec.newChatButton)?.contains(e.target)) {
      this.gate.newChat();
      this.newConversation();
      return;
    }
    const send = this.sendEl();
    if (!send?.contains(e.target)) return;
    const composer = this.one(this.spec.composer.selector);
    if (composer) this.userSendIntent(e, composer);
  };

  private pruneIntents(now: number): void {
    this.intents = this.intents.filter((i) => now - i.at <= USER_INTENT_MS).slice(-20);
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
  private planUserSend(userText: string): { intent: Intent; composed: string | null } {
    const now = Date.now();
    this.pruneIntents(now);
    const chat = this.chatId();
    const block = this.gate.pending(chat);
    // A message with the block is on its way in this chat: one copy is enough.
    const blockOnItsWay = this.intents.some((i) => i.block !== null && i.chatId === chat);
    if (block === null || blockOnItsWay) {
      const intent: Intent = { at: now, chatId: chat, text: userText, sent: userText, block: null };
      this.intents.push(intent);
      return { intent, composed: null };
    }
    // The exact block is already at the start (the user sends again what Galamay put in): it goes
    // out with this message, so no second copy is put in. Text that only looks like a block does
    // not count, so the real block still goes in front of it.
    if (startsWithBlock(userText, block)) {
      const intent: Intent = { at: now, chatId: chat, text: stripInstructions(userText, block), sent: userText, block };
      this.intents.push(intent);
      return { intent, composed: null };
    }
    const composed = composeWithInstructions(block, userText);
    const intent: Intent = { at: now, chatId: chat, text: userText, sent: composed, block };
    this.intents.push(intent);
    return { intent, composed };
  }

  /** A trusted send action by the user. Puts the held instruction block in front if needed. */
  private userSendIntent(e: Event, composer: Element): void {
    const userText = this.readComposer(composer);
    if (userText.trim() === '') return;
    // Galamay's own text waiting in the composer: the page sends it as it is, and it is that send.
    if (this.ownText(userText) !== null) return;
    const { intent, composed } = this.planUserSend(userText);
    if (composed === null) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    const drop = (): void => {
      this.intents = this.intents.filter((i) => i !== intent);
    };
    // When the block cannot go in as text, the user's text is put back and nothing is sent.
    this.typing++;
    void this.writeComposer(composer, composed)
      .then((written) => {
        if (written === 'ok') return this.waitFor(() => this.enabled(this.sendEl()), 3000);
        this.hooks.onUserSendFailed?.(written === 'attachment' ? 'pasted_as_attachment' : 'not_inserted');
        return false;
      })
      .then((ok) => {
        const btn = this.sendEl();
        if (!ok || !this.composerHolds(composed) || !this.enabled(btn)) {
          drop();
          return;
        }
        // The block counts as delivered only when the message with it is seen sent (see `userMessage`).
        intent.at = Date.now();
        btn.click();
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
   */
  async say(text: string): Promise<SendResult> {
    if (!this.started) return { ok: false, error: 'adapter_stopped' };
    if (this.typing > 0) return { ok: false, error: 'chat_busy' };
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
    this.typing++;
    try {
      return await this.saySend(composer, text);
    } finally {
      this.typing--;
      this.maybeHalt();
    }
  }

  private async saySend(composer: Element, text: string): Promise<SendResult> {
    // In use: the same plan as the user's own send. Not in use: nothing is observed, nothing planned.
    const planned = this.on ? this.planUserSend(text) : null;
    const intent = planned?.intent ?? null;
    const typed = planned?.composed ?? text;
    const dropIntent = (): void => {
      if (intent !== null) this.intents = this.intents.filter((i) => i !== intent);
    };
    const usersBefore = this.all(this.spec.userMessage).length;
    // Seen sent: the page's detection took the intent (in use), or the message shows on the page (not in use).
    const sent = (): boolean => {
      if (intent !== null) return !this.intents.includes(intent);
      const users = this.all(this.spec.userMessage);
      const last = users.at(-1);
      return users.length > usersBefore && last !== undefined && this.textKey(this.userTextOf(last)) === this.textKey(text);
    };
    /** Typed but not seen sent: left in the message box as it is; final. */
    const notSent = (): SendResult => ({ ok: false, error: 'not_sent' });

    const written = await this.writeComposer(composer, typed);
    if (written !== 'ok') {
      // The text did not arrive as text; the composer was emptied again and nothing went out.
      dropIntent();
      return { ok: false, error: written === 'attachment' ? 'pasted_as_attachment' : 'not_inserted' };
    }
    const canSend = await this.waitFor(() => sent() || this.enabled(this.sendEl()), 3000);
    if (sent()) return { ok: true };
    const now = this.one(this.spec.composer.selector);
    if (now === null || normalize(this.readComposer(now)) !== normalize(typed)) {
      if (now !== null && this.readComposer(now).trim() !== '') {
        // The user changed the message box meanwhile: their text is left alone.
        dropIntent();
        return { ok: false, error: 'composer_changed' };
      }
      // The box emptied: the page may be sending it. Only seeing it sent counts.
      return (await this.waitFor(sent, 10_000)) ? { ok: true } : notSent();
    }
    const btn = this.sendEl();
    if (!canSend || !this.enabled(btn)) {
      await this.clearComposer();
      dropIntent();
      return { ok: false, error: 'send_button_unavailable' };
    }
    if (intent !== null) intent.at = Date.now();
    btn.click();
    const press = { text: typed, get sent(): boolean { return sent(); } };
    return (await this.pressUntilSent(press)) ? { ok: true } : notSent();
  }

  /** Records that this block went into the chat shown now, with message `msg`. */
  private delivered(block: string, msg: MsgRef, text: string): void {
    const chat = this.chatId();
    const record = this.gate.markDelivered(chat, block);
    // A chat without an id yet: the record moves to its id only while this message is still on the page.
    if (chat === null) this.newChatMsg = { ...msg, compact: this.textKey(text) };
    if (record) this.hooks.onInstructionsDelivered?.(record);
  }

  /** Whether the adapter let the page go; read again after a call that may switch it off (a chat switch does). */
  private detached(): boolean {
    return !this.attached;
  }

  /** Runs after every DOM change: chat switches, new user messages, reply progress, state. */
  evaluate(): void {
    if (!this.started || !this.attached) return;
    const chat = this.chatId();
    const switched = chat !== this.lastChatId;
    if (switched) this.chatSwitched(this.lastChatId, chat);
    // The chat opened is one Galamay is not used in ("Only when I ask"): it let the page go.
    if (this.detached()) return;
    const onRoute = this.onRoute();
    if (onRoute !== this.lastOnRoute) {
      this.lastOnRoute = onRoute;
      // Without chat ids, leaving the chat pages and coming back is the only sign of another conversation.
      if (chat === null && !switched) {
        this.gate.newChat();
        this.newConversation();
      }
    }
    if (this.detached()) return;
    // Off the chat pages of the site nothing is read: only the state is told.
    if (onRoute) {
      this.scanUserMessages();
      this.trackReply();
    }
    for (const w of [...this.waiters]) w.check();
    const s = this.state();
    const problems = [...this.problems(), ...this.notes()].join(',');
    if (s !== this.lastState || problems !== this.lastProblems) {
      this.lastState = s;
      this.lastProblems = problems;
      this.hooks.onState?.(s);
    }
    // Switched off while a message carrying the block was on its way: it may have just been seen.
    if (!this.on) this.maybeHalt();
    // Galamay's text the page drew (or drew again) is collapsed soon after.
    this.fold?.schedule();
  }

  private chatSwitched(previous: string | null, next: string | null): void {
    this.lastChatId = next;
    // A chat without an id that gets one is the same conversation, unless what was sent in it
    // is gone from the page (the user opened another chat before the id came).
    const same = previous === null && next !== null && this.stillShown();
    const carried = same && this.newChatMsg !== null;
    const record = this.gate.chatChanged(previous, next, carried);
    this.newChatMsg = null;
    if (record) this.hooks.onInstructionsDelivered?.(record);
    if (!same) {
      // A different conversation: whatever we were waiting for belongs to the old one.
      this.resetConversation();
    } else if (this.expect !== null) {
      // A new chat just got its id: same conversation, persist the expectation under the id.
      const key = chatKey({ chatId: previous, session: this.sessionToken });
      const floor = this.floors.get(key);
      if (floor !== undefined) this.floors.set(chatKey(this.conv()), Math.max(floor, this.floors.get(chatKey(this.conv())) ?? 0));
      this.hooks.onExpect?.(this.expect.turn);
    }
    this.hooks.onChatChanged?.(previous, next, carried);
  }

  /** Whether the messages this page followed in the conversation without an id are still shown. */
  private stillShown(): boolean {
    const tracked: Array<MsgRef & { compact?: string }> = [];
    if (this.newChatMsg) tracked.push(this.newChatMsg);
    if (this.expect?.ask) tracked.push(this.expect.ask);
    if (tracked.length === 0) return true; // nothing was sent: nothing to carry over or to lose
    return tracked.some((m) => this.findAgain(m, this.spec.userMessage, m.compact) !== null);
  }

  /** The element of `m` on the page now: itself, its id, or (without ids) a message with the same text. */
  private findAgain(m: MsgRef, sel: string, text?: string): Element | null {
    if (m.el.isConnected && this.matches(m.el, sel)) return m.el;
    const all = this.all(sel);
    if (m.id !== null) return all.find((e) => this.msgId(e) === m.id) ?? null;
    if (text !== undefined && text !== '') return all.find((e) => this.textKey(this.userTextOf(e)) === text) ?? null;
    return null;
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

  /** Forgets the reply being followed: it belongs to a conversation the page no longer shows. */
  private resetConversation(): void {
    this.sessionToken = newSession();
    this.expect = null;
    this.current = null;
    this.stalled = false;
    this.newChatMsg = null;
    this.intents = [];
    this.late = [];
    this.clearStall();
    this.clearSettle();
    this.markAllSeen();
  }

  /** The user (or `newChat`) started a new chat. Without a chat id in the address, only this tells conversations apart. */
  private newConversation(): void {
    this.resetConversation();
    const id = this.chatId();
    this.hooks.onChatChanged?.(id, id, false);
  }

  private assistantsBefore(el: Element): number {
    let n = 0;
    for (const a of this.all(this.spec.assistantMessage)) {
      if (a.compareDocumentPosition(el) & 4 /* el follows a */) n++;
    }
    return n;
  }

  private isSeen(el: Element): boolean {
    if (this.seenUsers.has(el)) return true;
    const id = this.msgId(el);
    return id !== null && this.seenIds.has(id);
  }

  private markSeen(el: Element): void {
    this.seenUsers.add(el);
    const id = this.msgId(el);
    if (id === null || this.seenIds.has(id)) return;
    this.seenIds.add(id);
    if (this.seenIds.size > SEEN_IDS_MAX) {
      const oldest = this.seenIds.values().next();
      if (!oldest.done) this.seenIds.delete(oldest.value);
    }
  }

  /** Everything shown now is history. */
  private markAllSeen(): void {
    const users = this.all(this.spec.userMessage);
    for (const u of users) this.markSeen(u);
    this.lastUserCount = users.length;
  }

  /**
   * User messages that are new: below the last message already seen.
   * History the page loads above, or draws again, is never new. Only when no
   * seen message is left on the page (the page drew the whole list again and
   * the spec names no message id) are the ones past the earlier count new.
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
    const from = anchor >= 0 ? anchor + 1 : Math.min(this.lastUserCount, users.length);
    // A new message the page has not filled in yet is looked at again once it has text.
    const fresh = users.slice(from).filter((u) => !this.isSeen(u) && this.userTextOf(u) !== '');
    const unfilled = new Set(users.slice(from).filter((u) => !this.isSeen(u) && !fresh.includes(u)));
    for (const u of users) if (!unfilled.has(u)) this.markSeen(u);
    this.lastUserCount = users.length - unfilled.size;
    // One not filled in yet stays looked at for a while even once a later message is seen.
    if (unfilled.size > 0 && this.onItsWay(Date.now())) for (const u of unfilled) this.watchLate(u, '');
    for (const u of fresh) this.userMessage(u);
    this.recheckLate();
  }

  /** A message that is new on the page: Galamay's own text, the user's, or neither (history). */
  private userMessage(el: Element): void {
    const text = this.userTextOf(el);
    if (this.claim(el, text)) return;
    // Neither, as it reads now. While a send is on its way, the page may still be filling it in.
    if (this.onItsWay(Date.now())) this.watchLate(el, text);
  }

  /**
   * Takes a message on the page as Galamay's own text or as the message the
   * user sent. Returns false when it is neither (history rendered by the page).
   */
  private claim(el: Element, text: string): boolean {
    const own = this.ownText(text, true);
    if (own !== null) {
      this.unwatchLate(el);
      // Galamay's own text went out (by the send button, the user's Enter, or later by hand):
      // that send, never a user message.
      own.sent = true;
      this.ownTexts.splice(this.ownTexts.indexOf(own), 1);
      this.fold?.note(el, own.text);
      const turn = this.nextTurn(el);
      this.startExpecting(turn, el);
      this.hooks.onExpect?.(turn);
      return true;
    }
    this.pruneIntents(Date.now());
    const intent = this.intents.find((i) => this.sentBy(i, text));
    if (intent === undefined) return false;
    this.unwatchLate(el);
    this.intents = this.intents.filter((i) => i !== intent);
    if (intent.block !== null) {
      this.delivered(intent.block, this.ref(el), text);
      this.fold?.note(el, intent.sent);
    }
    const turn = this.nextTurn(el);
    this.startExpecting(turn, el);
    // What the user typed, as typed: the page may draw it otherwise (and the block with it).
    this.hooks.onUserMessage?.(intent.text, turn);
    return true;
  }

  /** Whether a text of Galamay's or a send of the user is waiting to be seen on the page. */
  private onItsWay(now: number): boolean {
    this.pruneIntents(now);
    return this.intents.length > 0 || this.ownTexts.some((o) => !o.sent && o.until >= now);
  }

  /**
   * A new message that matched nothing while a send was on its way: the page
   * may still be filling it in (a turn drawn first with only its menu icon,
   * its text a moment later). It is looked at again whenever its text
   * changes, for `LATE_TEXT_MS` after it appeared, and then left as history.
   */
  private watchLate(el: Element, text: string): void {
    const key = this.textKey(text);
    const known = this.late.find((l) => l.el === el);
    if (known !== undefined) {
      known.key = key;
      return;
    }
    this.late.push({ el, at: Date.now(), key });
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
      if (text === '' || key === l.key) continue;
      l.key = key;
      if (this.claim(l.el, text)) this.markSeen(l.el);
    }
  }

  /** Whether a message on the page is the one `intent` sent. White space may differ; nothing else may. */
  private sentBy(intent: Intent, shown: string): boolean {
    const c = this.textKey(shown);
    if (c === this.textKey(intent.sent)) return true;
    // The block in front, drawn by the page its own way: the start marker, and what the user typed at the end.
    return intent.block !== null && c.startsWith(this.textKey(INSTRUCTIONS_START)) && c.endsWith(this.textKey(intent.text));
  }

  /**
   * The turn of the reply to message `el`: above every turn used in this
   * conversation and above the replies shown before it. Fixed now; history
   * loaded later changes nothing.
   */
  private nextTurn(el: Element): number {
    const key = chatKey(this.conv());
    const floor = Math.max(this.floors.get(key) ?? 0, this.reported.get(key) ?? 0, this.expect?.turn ?? 0);
    const turn = Math.max(floor, this.assistantsBefore(el)) + 1;
    this.floors.set(key, turn);
    return turn;
  }

  private startExpecting(turn: number, ask: Element): void {
    this.expect = { turn, live: true, ask: this.ref(ask), again: false };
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
    return this.generating() && this.all(this.spec.assistantMessage).at(-1) === el;
  }

  private readReply(el: Element): string {
    return readReply(el, this.spec);
  }

  /** The reply's finished marker: on or inside the reply, or inside the turn wrapper the spec names. */
  private doneMarker(el: Element): boolean {
    const sel = this.spec.replyDone;
    if (!sel) return false;
    let scope: Element = el;
    if (this.spec.replyDoneScope) {
      try {
        scope = el.closest(this.spec.replyDoneScope) ?? el;
      } catch {
        scope = el;
      }
    }
    return this.within(scope, sel) !== null;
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
    const gone = this.asks.filter((a) => a.key === key && this.findAgain(a.ask, this.spec.userMessage, a.compact) === null);
    const turn = gone.length > 0 ? Math.min(...gone.map((a) => a.turn)) : this.reported.get(key);
    const last = users.at(-1);
    if (turn === undefined || last === undefined) return; // no reply of this conversation went to Galamay
    this.expect = { turn, live: true, ask: this.ref(last), again: true };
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
      this.expect = null;
      this.current = null;
      this.clearStall();
      return;
    }
    const generating = this.generating();
    // A reply written again counts only once it is seen in progress (without its finished
    // marker): a page that only shows its stop button for a moment writes nothing new.
    if (!this.current) this.current = { turn, text: '', sawGenerating: false, watched: this.expect.live && !this.expect.again, reply: null };
    const el = this.replyElement(this.current);
    if (generating) {
      this.current.sawGenerating = true;
      if (!this.expect.again) this.current.watched = true;
    }
    if (!el) return; // the reply has not started yet
    const text = this.readReply(el);
    if (text !== this.current.text) {
      this.current.text = text;
      this.clearSettle();
      this.unstall();
      this.hooks.onStream?.(turn, text);
    }
    const marker = this.doneMarker(el);
    if (!generating && !this.current.watched && (marker || (!this.spec.replyDone && text.length > 0))) {
      // First seen already finished: it was on the page before (for example
      // rendered again after a reload), not a reply we watched arrive.
      if ((this.reported.get(key) ?? 0) < turn) this.reported.set(key, turn);
      this.expect = null;
      this.current = null;
      this.stalled = false;
      this.clearStall();
      this.clearSettle();
      return;
    }
    if (!marker) this.current.watched = true;
    if (generating) {
      // Quiet time counts only once the page stopped writing.
      this.clearSettle();
      return;
    }

    const afterMarker = this.spec.settleAfterDone === true && this.spec.replyDone !== undefined;
    if (marker && !afterMarker) {
      this.finish(el, turn, text);
      return;
    }
    // With `settleAfterDone` the marker must be there, and then the text must stay quiet.
    const mayFinish = text.length > 0 && (afterMarker ? marker : this.current.sawGenerating || !this.spec.replyDone);
    if (!mayFinish) return;
    if (this.settleDue) {
      this.finish(el, turn, text);
      return;
    }
    if (this.settleTimer === null) {
      this.settleTimer = setTimeout(() => {
        this.settleTimer = null;
        this.settleDue = true;
        this.evaluate();
      }, this.spec.settleMs);
    }
  }

  /**
   * The element of the reply awaited: the one already followed (found again
   * by its id when the page drew it anew), else the first assistant message
   * after the message that asked for it and before the next user message.
   */
  private replyElement(cur: NonNullable<ChatAdapter['current']>): Element | null {
    if (cur.reply !== null) {
      const again = this.findAgain(cur.reply, this.spec.assistantMessage);
      if (again !== null) {
        cur.reply.el = again;
        return again;
      }
      // The element followed is on the page but no longer a reply: the page marked it as
      // something else after it appeared (a thought turn). Its text is not the reply's.
      if (cur.reply.el.isConnected && !this.matches(cur.reply.el, this.spec.assistantMessage)) {
        cur.reply = null;
        cur.text = '';
      }
    }
    const ask = this.askElement();
    if (ask === null) return null;
    const follows = (a: Element, b: Element): boolean => (a.compareDocumentPosition(b) & 4) !== 0;
    const next = this.all(this.spec.userMessage).find((u) => follows(ask, u));
    const el = this.all(this.spec.assistantMessage).find((a) => follows(ask, a) && (next === undefined || follows(a, next))) ?? null;
    if (el !== null) cur.reply = this.ref(el);
    return el;
  }

  /** The message that asked for the reply awaited; after a reload (not seen asked), the newest user message. */
  private askElement(): Element | null {
    const e = this.expect;
    if (e === null) return null;
    if (e.ask !== null) {
      const again = this.findAgain(e.ask, this.spec.userMessage, this.textKey(this.userTextOf(e.ask.el)));
      if (again !== null) {
        e.ask.el = again;
        return again;
      }
    }
    return this.all(this.spec.userMessage).at(-1) ?? null;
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
    const key = chatKey(this.conv());
    const again = this.expect?.again === true;
    if ((this.reported.get(key) ?? 0) < turn) this.reported.set(key, turn);
    if ((this.floors.get(key) ?? 0) < turn) this.floors.set(key, turn);
    this.expect = null;
    this.current = null;
    this.stoppedByUs = false;
    this.stalled = false;
    this.clearStall();
    this.clearSettle();
    const before = this.lastReply.get(key);
    this.lastReply.set(key, { turn, text });
    if (again && before?.turn === turn && before.text === text) return;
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
      if (this.expect !== null) {
        this.stalled = true;
        this.evaluate();
      }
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
