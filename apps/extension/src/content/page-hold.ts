/**
 * The one hold of a chat page once the user has given it a page file: Galamay
 * sends nothing of its own until a new message of the user is on the page.
 * There is one for the page, whatever chat it shows, since a site may carry
 * its message box from chat to chat.
 *
 * "New" is read from the page: the user's messages that were there when the
 * file was attached are remembered, and one below the last of them is new.
 * That works for a message with a file and no text, and for one sent while
 * Galamay was off. Where the page cannot tell (the last message known is not
 * shown, the newest messages are not on screen, another conversation that has
 * not settled), the hold stays.
 */

/** A conversation just opened is read only once it has not changed for this long. */
export const SETTLE_MS = 3000;

export interface UserRow {
  el: Element;
  /** The site's id of the message, and its list key, where it has them. */
  id: string | null;
  key: string | null;
  /** The message's text as compared, '' for none. */
  text: string;
}

export interface HoldPage {
  /** The chat shown has this id; null for a new chat that has none. */
  chat(): string | null;
  /** The page shown is one Galamay reads. */
  readable(): boolean;
  /** The user's messages on the page, in order. */
  rows(): UserRow[];
  /** A row that says nothing about the file: Galamay's own message, or one sent before it was attached. */
  notNew(el: Element): boolean;
  /** A chat with an id that rightly shows no message yet. */
  emptyChat(): boolean;
  /** A reply is being written. */
  busy(): boolean;
  /** The newest messages are on screen (a long list may hold only what is). */
  atEnd(last: Element): boolean;
}

const same = (a: UserRow, b: UserRow): boolean => a.el === b.el || (a.id !== null && a.id === b.id) || (a.key !== null && a.key === b.key);

/** Where the last message known is now; -1 when it cannot be found. */
function placeOf(last: UserRow, rows: readonly UserRow[]): number {
  const at = rows.findIndex((r) => same(r, last));
  if (at >= 0 || last.text === '') return at;
  // Drawn again as another element: the last one that reads the same, so that nothing older counts as new.
  for (let i = rows.length - 1; i >= 0; i--) {
    const r = rows[i];
    if (r && r.text === last.text && (r.id === null || last.id === null) && (r.key === null || last.key === null)) return i;
  }
  return -1;
}

/** `S`: what the adapter keeps of a send of the user's. */
export class PageHold<S extends object> {
  /** The user's messages of the conversation shown, as they were; null while they are not known. */
  private known: UserRow[] | null = null;
  /** The list from before the address changed, until it is known whether that was another conversation. */
  private kept: UserRow[] | null = null;
  private chat: string | null;
  private seen = '';
  private since = 0;

  /** `before`: the sends already under way when the file was attached. */
  constructor(
    private readonly page: HoldPage,
    readonly before: ReadonlySet<S>,
  ) {
    this.chat = page.chat();
    this.take(page.rows());
  }

  private take(rows: UserRow[]): void {
    const last = rows.at(-1);
    if (last === undefined) this.known = this.chat !== null && !this.page.emptyChat() ? null : [];
    else this.known = this.page.atEnd(last.el) ? rows : null;
    if (this.known !== null) this.kept = null;
  }

  /** The user's send `intent` was seen on the page: true when the file went with it. */
  sent(intent: S): boolean {
    return !this.before.has(intent);
  }

  /** Another conversation is shown: its messages are old ones, and are read once it has settled. */
  another(): void {
    this.kept = this.known ?? this.kept;
    this.known = null;
    this.chat = this.page.chat();
    this.seen = '';
  }

  /** The new chat got its address: the same conversation. */
  carry(): void {
    this.known ??= this.kept;
    this.kept = null;
    this.chat = this.page.chat();
  }

  /** Looks at the page; true when a new message of the user is on it. */
  check(now = Date.now()): boolean {
    if (!this.page.readable()) return false;
    // Nobody said the chat changed (Galamay is off): it cannot be told that it is the same.
    if (this.page.chat() !== this.chat) this.another();
    const known = this.known;
    if (known === null) {
      this.settle(now);
      return false;
    }
    const rows = this.page.rows();
    const last = known.at(-1);
    let from = 0;
    if (last !== undefined) {
      const at = placeOf(last, rows);
      if (at < 0) return false;
      from = at + 1;
    }
    const fresh = rows.slice(from).filter((r) => !known.some((k) => same(r, k)) && !this.page.notNew(r.el));
    // Several at once where none were known: a conversation being drawn before the address says so.
    if (last === undefined && fresh.length > 1) this.another();
    else if (fresh.length > 0) return true;
    // Kept up to date: a row drawn again, or one that says nothing about the file, is not new next time either.
    else if (rows.length > 0) this.known = rows;
    return false;
  }

  private settle(now: number): void {
    const rows = this.page.rows();
    const seen = JSON.stringify([this.chat, rows.map((r) => [r.id, r.key, r.text])]);
    if (seen !== this.seen || this.page.busy()) {
      this.seen = seen;
      this.since = now;
    } else if (now - this.since >= SETTLE_MS) this.take(rows);
  }
}
