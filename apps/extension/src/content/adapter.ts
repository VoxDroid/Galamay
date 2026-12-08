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
 */
import type { AdapterState } from '../shared/protocol.ts';
import type { ProviderSpec } from '../providers/spec.ts';
import { readEditable, toMarkdown, toPlainText } from './extract.ts';
import {
  InstructionGate,
  composeWithInstructions,
  startsWithBlock,
  stripInstructions,
  type DeliveryRecord,
} from './instructions.ts';
import { chatKey, newSession, type Conv } from '../shared/internal.ts';

export interface Reply {
  turn: number;
  text: string;
  complete: boolean;
}

export interface AdapterHooks {
  onState?(state: AdapterState): void;
  /** The user sent a message. `turn` is the assistant turn that will answer it. */
  onUserMessage?(text: string, turn: number): void;
  /** Text sent by `send()` went out; a reply for `turn` is expected. */
  onExpect?(turn: number): void;
  onStream?(turn: number, text: string): void;
  onDone?(reply: Reply): void;
  onChatChanged?(previous: string | null, next: string | null): void;
  onInstructionsDelivered?(record: DeliveryRecord): void;
}

export type SendResult = { ok: true } | { ok: false; error: string };

/** How long a trusted send action (Enter or a click on send) counts as the reason for a new user message. */
const USER_INTENT_MS = 15_000;

function normalize(s: string): string {
  return s.replace(/\r\n/g, '\n').trim();
}

export class ChatAdapter {
  readonly spec: ProviderSpec;
  readonly gate = new InstructionGate();
  private readonly win: Window & typeof globalThis;
  private readonly doc: Document;
  private readonly hooks: AdapterHooks;
  private readonly chatRe: RegExp | null;

  private observer: MutationObserver | null = null;
  private started = false;
  private lastState: AdapterState | null = null;
  private lastChatId: string | null = null;
  private lastUserCount = 0;
  private userIntentAt = -Infinity;
  private pendingOwnSend: string | null = null;
  /**
   * The reply awaited. `live` is true when this page saw the message that
   * asked for it; false when it was restored after a reload, in which case
   * only a reply seen in progress counts (see `current.watched`).
   */
  private expect: { turn: number; live: boolean } | null = null;
  private readonly reported = new Map<string, number>();
  /**
   * The reply being followed. `watched` starts true for a live expectation
   * and turns true once the reply is seen in progress (the stop button, or
   * the reply without its finished marker). A reply for a restored
   * expectation that is first seen already finished was on the page before
   * this page load, and is not reported.
   */
  private current: { turn: number; text: string; sawGenerating: boolean; watched: boolean } | null = null;
  /** Random token for this page load and conversation; renewed when a new chat starts. */
  private sessionToken = newSession();
  private stoppedByUs = false;
  private stalled = false;
  private stallTimer: ReturnType<typeof setTimeout> | null = null;
  private settleTimer: ReturnType<typeof setTimeout> | null = null;
  private settleDue = false;
  private lastInsertedBlock: string | null = null;
  private sendChain: Promise<unknown> = Promise.resolve();
  private readonly waiters = new Set<{ check: () => void; cancel: () => void }>();

  constructor(spec: ProviderSpec, win: Window & typeof globalThis, hooks: AdapterHooks = {}) {
    this.spec = spec;
    this.win = win;
    this.doc = win.document;
    this.hooks = hooks;
    this.chatRe = spec.chatIdPattern ? new RegExp(spec.chatIdPattern) : null;
  }

  // ---- lifecycle ---------------------------------------------------------

  start(): void {
    if (this.started) return;
    this.started = true;
    this.lastChatId = this.chatId();
    this.lastUserCount = this.all(this.spec.userMessage).length;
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
      attributeFilter: ['hidden', 'disabled', 'aria-disabled', 'class', 'style', 'data-state', 'data-stopped'],
    });
    this.evaluate();
  }

  dispose(): void {
    this.observer?.disconnect();
    this.observer = null;
    this.win.removeEventListener('keydown', this.onKeyDown, true);
    this.win.removeEventListener('click', this.onClick, true);
    this.win.removeEventListener('popstate', this.onNavigate);
    this.win.removeEventListener('hashchange', this.onNavigate);
    this.clearStall();
    this.clearSettle();
    for (const w of [...this.waiters]) w.cancel();
    this.started = false;
  }

  /** State the background remembers for this tab (after a reload or a worker restart). */
  restore(init: {
    instructions: string | null;
    delivered: Record<string, string>;
    expect: { key: string; turn: number } | null;
    reported: Record<string, number>;
  }): void {
    this.gate.restore(init.delivered);
    if (init.instructions !== null && this.gate.heldText === null) this.gate.hold(init.instructions);
    for (const [chat, turn] of Object.entries(init.reported)) {
      if ((this.reported.get(chat) ?? 0) < turn) this.reported.set(chat, turn);
    }
    const key = chatKey(this.conv());
    if (this.expect === null && init.expect !== null && init.expect.key === key) {
      if ((this.reported.get(key) ?? 0) < init.expect.turn) {
        this.expect = { turn: init.expect.turn, live: false };
        this.armStall();
      }
    }
    this.evaluate();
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

  state(): AdapterState {
    const s = this.spec.states;
    if (s.captcha && this.visible(this.one(s.captcha))) return 'captcha';
    if (s.signedOut && this.visible(this.one(s.signedOut))) return 'signed_out';
    if (s.messageCap && this.visible(this.one(s.messageCap))) return 'message_cap';
    if (this.stalled || (s.needsUser && this.visible(this.one(s.needsUser)))) return 'needs_user';
    if (s.error && this.visible(this.one(s.error))) return 'error';
    // Health check: without a composer and a message list the adapter cannot work.
    if (!this.one(this.spec.composer.selector) || !this.one(this.spec.messageList)) return 'error';
    if (this.generating() || this.expect !== null) return 'busy';
    return 'ready';
  }

  // ---- actions -------------------------------------------------------------

  /** Types `text` into the composer and sends it. Calls run one after another. */
  send(text: string): Promise<SendResult> {
    const run = this.sendChain.then(() => this.sendNow(text));
    this.sendChain = run.catch(() => undefined);
    return run;
  }

  /** Presses the provider's stop button if a reply is being written. */
  stop(): boolean {
    const btn = this.one(this.spec.stopButton);
    if (!this.visible(btn) || !(btn instanceof this.win.HTMLElement)) return false;
    this.stoppedByUs = true;
    btn.click();
    return true;
  }

  /** Starts a new chat with the provider's own button. */
  newChat(): boolean {
    if (!this.spec.newChatButton) return false;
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

  private visible(el: Element | null): boolean {
    if (!el || !el.isConnected) return false;
    if (el.closest('[hidden]') || el.closest('[aria-hidden="true"]')) return false;
    const style = this.win.getComputedStyle(el);
    return style.display !== 'none' && style.visibility !== 'hidden';
  }

  private enabled(el: Element | null): el is HTMLElement {
    if (!(el instanceof this.win.HTMLElement) || !this.visible(el)) return false;
    if ((el as HTMLButtonElement).disabled) return false;
    return el.getAttribute('aria-disabled') !== 'true';
  }

  private generating(): boolean {
    return this.visible(this.one(this.spec.stopButton));
  }

  private readComposer(el: Element): string {
    if (el instanceof this.win.HTMLTextAreaElement || el instanceof this.win.HTMLInputElement) return el.value;
    return readEditable(el);
  }

  /** A rich editor (contenteditable). Checked by attribute as well, for engines without isContentEditable. */
  private editable(el: Element): el is HTMLElement {
    return (
      el instanceof this.win.HTMLElement &&
      (el.isContentEditable || el.closest('[contenteditable]:not([contenteditable="false"])') !== null)
    );
  }

  /** The composer now holds exactly `text` (up to surrounding whitespace). */
  private composerHolds(text: string): boolean {
    const el = this.one(this.spec.composer.selector);
    return el !== null && normalize(this.readComposer(el)) === normalize(text);
  }

  /**
   * Replaces everything in the composer with `text` (empty text clears it).
   *
   * Rich editors (ProseMirror, Lexical and the like) keep their own model and
   * ignore DOM changes they did not make, so the text goes in through input
   * events they listen to, in this order, stopping at the first one the page
   * takes: a paste with the text as `text/plain`, then a `beforeinput`, then
   * `execCommand`, and only as a last resort a direct DOM write. When the
   * page takes an event, its editor may apply the change a moment later, so
   * this waits for it instead of trying the next way (that could type twice).
   */
  private async writeComposer(el: Element, text: string): Promise<void> {
    if (el instanceof this.win.HTMLTextAreaElement || el instanceof this.win.HTMLInputElement) {
      el.focus();
      el.value = text;
      el.dispatchEvent(new this.win.Event('input', { bubbles: true }));
      el.dispatchEvent(new this.win.Event('change', { bubbles: true }));
      return;
    }
    if (!this.editable(el)) return;
    el.focus();
    const selectAll = (): void => {
      const sel = this.win.getSelection();
      if (!sel) return;
      const range = this.doc.createRange();
      range.selectNodeContents(el);
      sel.removeAllRanges();
      sel.addRange(range);
    };
    const taken = async (ev: Event): Promise<boolean> => {
      selectAll();
      el.dispatchEvent(ev);
      if (!ev.defaultPrevented) return false;
      await this.waitFor(() => this.composerHolds(text), 1000);
      return true;
    };

    // Some engines (and jsdom) have neither.
    if (text !== '' && 'DataTransfer' in this.win && 'ClipboardEvent' in this.win) {
      const data = new this.win.DataTransfer();
      data.setData('text/plain', text);
      if (await taken(new this.win.ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }))) return;
    }
    const inputType = text === '' ? 'deleteContentBackward' : 'insertText';
    const before = new this.win.InputEvent('beforeinput', {
      inputType,
      data: text === '' ? null : text,
      bubbles: true,
      cancelable: true,
    });
    if (await taken(before)) return;

    selectAll();
    const exec: unknown = Reflect.get(this.doc, 'execCommand');
    try {
      if (typeof exec === 'function') {
        Reflect.apply(exec, this.doc, text === '' ? ['delete', false] : ['insertText', false, text]);
      }
    } catch {
      // fall back below
    }
    if (this.composerHolds(text)) return;
    el.textContent = text;
    el.dispatchEvent(new this.win.InputEvent('input', { bubbles: true, inputType, data: text }));
  }

  /**
   * Resolves true as soon as `cond` holds, false after `timeoutMs`. Checked
   * after every DOM change the adapter observes (see `evaluate`).
   */
  private waitFor(cond: () => boolean, timeoutMs: number): Promise<boolean> {
    if (cond()) return Promise.resolve(true);
    return new Promise((resolve) => {
      let done = false;
      const finish = (v: boolean): void => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        this.waiters.delete(waiter);
        resolve(v);
      };
      const waiter = { check: (): void => (cond() ? finish(true) : undefined), cancel: (): void => finish(false) };
      const timer = setTimeout(() => finish(cond()), timeoutMs);
      this.waiters.add(waiter);
    });
  }
  private async sendNow(text: string): Promise<SendResult> {
    if (!this.started) return { ok: false, error: 'adapter_stopped' };
    const state = this.state();
    if (state !== 'ready') return { ok: false, error: `provider_${state}` };
    const composer = this.one(this.spec.composer.selector);
    if (!composer) return { ok: false, error: 'composer_not_found' };
    if (this.readComposer(composer).trim() !== '') return { ok: false, error: 'composer_not_empty' };

    await this.writeComposer(composer, text);
    const canSend = await this.waitFor(() => this.enabled(this.one(this.spec.sendButton)), 3000);
    const now = this.one(this.spec.composer.selector);
    if (!now || normalize(this.readComposer(now)) !== normalize(text)) {
      // Someone (the user) changed the composer meanwhile: leave their text alone.
      return { ok: false, error: 'composer_changed' };
    }
    const btn = this.one(this.spec.sendButton);
    if (!canSend || !this.enabled(btn)) {
      await this.writeComposer(now, '');
      return { ok: false, error: 'send_button_unavailable' };
    }
    this.pendingOwnSend = text;
    btn.click();
    const sent = await this.waitFor(() => this.pendingOwnSend !== text, 10_000);
    if (!sent) {
      this.pendingOwnSend = null;
      return { ok: false, error: 'not_sent' };
    }
    return { ok: true };
  }

  private readonly onNavigate = (): void => this.evaluate();

  private readonly onKeyDown = (e: KeyboardEvent): void => {
    if (!e.isTrusted || e.key !== 'Enter' || e.shiftKey || e.altKey || e.isComposing) return;
    const composer = this.one(this.spec.composer.selector);
    if (!composer || !(e.target instanceof this.win.Node) || !composer.contains(e.target)) return;
    this.userSendIntent(e, composer);
  };

  private readonly onClick = (e: MouseEvent): void => {
    if (!e.isTrusted || !(e.target instanceof this.win.Node)) return;
    const stop = this.one(this.spec.stopButton);
    if (stop?.contains(e.target)) {
      this.stoppedByUs = true; // the user stopped the reply; it is not complete
      return;
    }
    if (this.spec.newChatButton && this.one(this.spec.newChatButton)?.contains(e.target)) {
      this.gate.newChat();
      this.newConversation();
      return;
    }
    const send = this.one(this.spec.sendButton);
    if (!send?.contains(e.target)) return;
    const composer = this.one(this.spec.composer.selector);
    if (composer) this.userSendIntent(e, composer);
  };

  /** A trusted send action by the user. Puts the held instruction block in front if needed. */
  private userSendIntent(e: Event, composer: Element): void {
    const userText = this.readComposer(composer);
    if (userText.trim() === '') return;
    this.userIntentAt = Date.now();
    const block = this.gate.pending(this.chatId());
    if (block === null) return;
    // The exact block is already at the start (the user sends again what Galamay put in): it goes
    // out with this message, so it counts as delivered and no second copy is put in. Text that only
    // looks like a block does not count, so the real block still goes in front of it.
    if (startsWithBlock(userText, block)) {
      this.delivered(block);
      return;
    }
    e.preventDefault();
    e.stopImmediatePropagation();
    const composed = composeWithInstructions(block, userText);
    this.lastInsertedBlock = block;
    void this.writeComposer(composer, composed)
      .then(() => this.waitFor(() => this.enabled(this.one(this.spec.sendButton)), 3000))
      .then((ok) => {
        const now = this.one(this.spec.composer.selector);
        const btn = this.one(this.spec.sendButton);
        if (!ok || !now || normalize(this.readComposer(now)) !== normalize(composed) || !this.enabled(btn)) return;
        // Counted only now, as it is sent: a page that does not take the text or never enables
        // its send button cannot make the block count as delivered without it being sent.
        this.delivered(block);
        this.userIntentAt = Date.now();
        btn.click();
      });
  }

  /** Records that this block goes into the chat shown now. */
  private delivered(block: string): void {
    const record = this.gate.markDelivered(this.chatId(), block);
    if (record) this.hooks.onInstructionsDelivered?.(record);
  }

  /** Runs after every DOM change: chat switches, new user messages, reply progress, state. */
  evaluate(): void {
    if (!this.started) return;
    const chat = this.chatId();
    if (chat !== this.lastChatId) this.chatSwitched(this.lastChatId, chat);
    this.scanUserMessages();
    this.trackReply();
    for (const w of [...this.waiters]) w.check();
    const s = this.state();
    if (s !== this.lastState) {
      this.lastState = s;
      this.hooks.onState?.(s);
    }
  }

  private chatSwitched(previous: string | null, next: string | null): void {
    this.lastChatId = next;
    const record = this.gate.chatChanged(previous, next);
    if (record) this.hooks.onInstructionsDelivered?.(record);
    if (previous !== null) {
      // A different conversation: whatever we were waiting for belongs to the old one.
      this.resetConversation();
    } else if (next !== null && this.expect !== null) {
      // A new chat just got its id: same conversation, persist the expectation under the id.
      this.hooks.onExpect?.(this.expect.turn);
    }
    this.hooks.onChatChanged?.(previous, next);
  }

  /** Forgets the reply being followed: it belongs to a conversation the page no longer shows. */
  private resetConversation(): void {
    this.sessionToken = newSession();
    this.expect = null;
    this.current = null;
    this.stalled = false;
    this.clearStall();
    this.clearSettle();
    this.lastUserCount = this.all(this.spec.userMessage).length;
  }

  /** The user (or `newChat`) started a new chat. Without a chat id in the address, only this tells conversations apart. */
  private newConversation(): void {
    this.resetConversation();
    const id = this.chatId();
    this.hooks.onChatChanged?.(id, id);
  }

  private assistantsBefore(el: Element): number {
    let n = 0;
    for (const a of this.all(this.spec.assistantMessage)) {
      if (a.compareDocumentPosition(el) & 4 /* el follows a */) n++;
    }
    return n;
  }

  private scanUserMessages(): void {
    const users = this.all(this.spec.userMessage);
    const count = users.length;
    if (count <= this.lastUserCount) {
      this.lastUserCount = count;
      return;
    }
    this.lastUserCount = count;
    const last = users[count - 1];
    if (!last) return;
    const text = toPlainText(last);
    const turn = this.assistantsBefore(last) + 1;
    if (this.pendingOwnSend !== null && normalize(text) === normalize(this.pendingOwnSend)) {
      this.pendingOwnSend = null;
      this.startExpecting(turn);
      this.hooks.onExpect?.(turn);
      return;
    }
    if (Date.now() - this.userIntentAt > USER_INTENT_MS) return; // history rendered by the page, not a new message
    this.userIntentAt = -Infinity;
    const block = this.lastInsertedBlock ?? this.gate.heldText;
    this.startExpecting(turn);
    this.hooks.onUserMessage?.(stripInstructions(text, block), turn);
  }

  private startExpecting(turn: number): void {
    this.expect = { turn, live: true };
    this.current = null;
    this.stoppedByUs = false;
    this.stalled = false;
    this.clearSettle();
    this.armStall();
  }

  private readReply(el: Element): string {
    const content = this.spec.assistantContent ? (el.querySelector(this.spec.assistantContent) ?? el) : el;
    return this.spec.extract === 'markdown'
      ? toMarkdown(content, this.spec.replyIgnore)
      : toPlainText(content, this.spec.replyIgnore);
  }

  private trackReply(): void {
    if (this.expect === null) return;
    const turn = this.expect.turn;
    const key = chatKey(this.conv());
    if ((this.reported.get(key) ?? 0) >= turn) {
      this.expect = null;
      this.current = null;
      this.clearStall();
      return;
    }
    const generating = this.generating();
    const el = this.all(this.spec.assistantMessage)[turn - 1];
    if (!this.current) this.current = { turn, text: '', sawGenerating: false, watched: this.expect.live };
    if (generating) {
      this.current.sawGenerating = true;
      this.current.watched = true;
    }
    if (!el) return; // the reply has not started yet
    const text = this.readReply(el);
    if (text !== this.current.text) {
      this.current.text = text;
      this.clearSettle();
      this.unstall();
      this.hooks.onStream?.(turn, text);
    }
    const marker = this.spec.replyDone ? el.querySelector(this.spec.replyDone) !== null : false;
    if (!generating && !this.current.watched && (marker || (!this.spec.replyDone && text.length > 0))) {
      // First seen already finished: it was on the page before (for example
      // rendered again after a reload), not a reply we watched arrive.
      this.reported.set(key, turn);
      this.expect = null;
      this.current = null;
      this.stalled = false;
      this.clearStall();
      this.clearSettle();
      return;
    }
    if (!marker) this.current.watched = true;
    if (generating) return;

    if (marker) {
      this.finish(el, turn, text);
      return;
    }
    const mayFinish = text.length > 0 && (this.current.sawGenerating || !this.spec.replyDone);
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
    this.reported.set(chatKey(this.conv()), turn);
    this.expect = null;
    this.current = null;
    this.stoppedByUs = false;
    this.stalled = false;
    this.clearStall();
    this.clearSettle();
    this.hooks.onDone?.({ turn, text, complete });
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
