/**
 * Which conversations Galamay is used in on this page (see `Mode`).
 *
 * - `every`: every conversation.
 * - `ask`: only one the user chose in the side panel ("Use Galamay in this
 *   chat"). A chat with an id is chosen by its id, which the background keeps
 *   for the browser session and gives every page of the site. A chat without
 *   an id yet is chosen for this page until it is replaced (the site's New
 *   chat, another chat opened); when it gets its id with a message sent in
 *   it, it is the same conversation and its id is kept as chosen.
 * - `off`: none.
 *
 * In a conversation Galamay is not used in, the adapter is switched off for
 * it (`ChatAdapter.setActive`), with the same rules as switching Galamay off:
 * nothing is added to the user's messages, nothing is typed, nothing is read
 * or reported, and what Galamay was typing right then is finished first.
 * While the adapter is off it does not watch the page, so the address is
 * looked at once a second (and on history changes) to notice a chosen chat
 * being opened; nothing else of the page is read.
 */
import { NOT_IN_USE, SWITCHED_OFF, type Mode } from '../shared/internal.ts';

/** What of the adapter this needs. */
export interface EngageTarget {
  setActive(on: boolean): void;
  chatId(): string | null;
  sayOff(words: string): void;
}

/** How often the address is looked at while Galamay is not used in the chat shown. */
export const WATCH_MS = 1000;

export class Engagement {
  private mode: Mode = 'ask';
  private readonly chosen = new Set<string>();
  /** The conversation without an id shown now was chosen. */
  private chosenHere = false;
  private timer: ReturnType<typeof setInterval> | null = null;
  private watchedId: string | null = null;
  private told: { on: boolean; chatId: string | null } | null = null;

  constructor(
    private readonly target: EngageTarget,
    private readonly win: Window,
    /** Tells the background whether the conversation shown is in use (`remember`: keep or drop its id). */
    private readonly report: (on: boolean, chatId: string | null, remember: boolean) => void,
  ) {}

  /** The mode and the chosen chats from the background, without applying them yet. */
  configure(mode: Mode, chosen: readonly string[]): void {
    this.mode = mode;
    this.chosen.clear();
    for (const id of chosen) this.chosen.add(id);
    // The background starts every page as "not in use" when it says hello, also after its own restart with
    // this page still open: whatever was told before is forgotten there, so the next `apply` tells it again.
    this.told = null;
  }

  setMode(mode: Mode): void {
    this.mode = mode;
    this.apply();
  }

  /** The chosen chats changed in another tab. */
  setChosen(ids: readonly string[]): void {
    this.chosen.clear();
    for (const id of ids) this.chosen.add(id);
    this.apply();
  }

  /** Whether the conversation shown now was chosen. */
  get inUse(): boolean {
    const id = this.target.chatId();
    return id !== null ? this.chosen.has(id) : this.chosenHere;
  }

  /** Whether Galamay works in the conversation shown now. */
  get wanted(): boolean {
    return this.mode === 'every' || (this.mode === 'ask' && this.inUse);
  }

  /** The user pressed "Use Galamay in this chat" (`on`) or "Stop using Galamay in this chat" in the side panel. */
  use(on: boolean): void {
    if (this.mode !== 'ask') return;
    const id = this.target.chatId();
    if (id !== null) {
      if (on) this.chosen.add(id);
      else this.chosen.delete(id);
    } else this.chosenHere = on;
    this.told = { on, chatId: id };
    this.report(on, id, true);
    this.apply();
  }

  /** The adapter saw the page show another conversation (see `AdapterHooks.onChatChanged`). */
  chatChanged(previous: string | null, next: string | null, carried: boolean): void {
    if (carried && next !== null && this.chosenHere) {
      // The chat chosen before it had an id got one: the same conversation, chosen by its id from now on.
      this.chosen.add(next);
      this.told = { on: true, chatId: next };
      this.report(true, next, true);
    }
    if (previous !== next || previous === null) this.chosenHere = false;
    this.apply();
  }

  /** Switches the adapter on or off for the conversation shown, and tells the background when that changed. */
  apply(): void {
    this.target.sayOff(this.mode === 'off' ? SWITCHED_OFF : NOT_IN_USE);
    this.target.setActive(this.wanted);
    const now = { on: this.inUse, chatId: this.target.chatId() };
    if (this.told === null || this.told.on !== now.on || this.told.chatId !== now.chatId) {
      this.told = now;
      this.report(now.on, now.chatId, false);
    }
    this.watch(this.mode === 'ask' && !this.wanted);
  }

  dispose(): void {
    this.watch(false);
  }

  private watch(on: boolean): void {
    if (!on) {
      if (this.timer !== null) {
        clearInterval(this.timer);
        this.timer = null;
        this.win.removeEventListener('popstate', this.onNavigate);
        this.win.removeEventListener('hashchange', this.onNavigate);
      }
      return;
    }
    this.watchedId = this.target.chatId();
    if (this.timer !== null) return;
    this.timer = setInterval(this.onNavigate, WATCH_MS);
    this.win.addEventListener('popstate', this.onNavigate);
    this.win.addEventListener('hashchange', this.onNavigate);
  }

  private readonly onNavigate = (): void => {
    const id = this.target.chatId();
    if (id === this.watchedId) return;
    this.watchedId = id;
    // Another chat was opened while Galamay was not used: a chat without an id is never a chosen one.
    this.chosenHere = false;
    this.apply();
  };
}
