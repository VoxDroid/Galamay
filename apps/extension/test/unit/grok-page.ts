/**
 * The Grok-shaped fake page and the page's side of the wire, shared by the
 * Grok first-reply tests (grok-first-reply.test.ts, grok-id-judgement.test.ts).
 * It uses the real Grok spec. The background half is a small copy of what
 * src/background/index.ts does with `user_message`, `expect` and
 * `assistant_done` (it needs chrome globals), built on the real `wireChat`,
 * `chatKey` and `noteTurn`.
 */
import { ChatAdapter } from '../../src/content/adapter.ts';
import { grokProvider as spec } from '../../src/providers/grok.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { chatKey, type Conv } from '../../src/shared/internal.ts';
import { emptyState, noteTurn, wireChat, type TabRecord } from '../../src/background/state.ts';
import { CALL, proseMirror } from './provider-fixtures.ts';

export const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';
export const PROMPT = 'Please list the files in my downloads folder and tell me what you see there.';
export const REQUEST = `\`\`\`galamay\n${CALL}\n\`\`\``;
export const RID_A = '00000000-0000-4000-8000-0000000000a1';
export const RID_B = '00000000-0000-4000-8000-0000000000b2';

// ---- the page --------------------------------------------------------------

/** A made-up element for the pages here. */
function el(name: string, attrs: Record<string, string> = {}, children: Array<Node | string> = []): HTMLElement {
  const e = document.createElement(name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  e.append(...children);
  return e;
}

/**
 * A user's text drawn the way Grok draws it since 2026-12-15 (seen in a saved
 * page, written here by hand with made-up words): lines that start with "- "
 * are a list (`ul > li`, the marker gone), a fenced block is a code card
 * (`div[data-markdown-code]` with a `bdi` label, a "Copy code" button and
 * `pre > code`; the fence lines are gone), and the other lines are paragraphs
 * (a `br` between the lines of one). The button has the words "Copy code" in it.
 */
export function drawGrokMarkdown(text: string): HTMLElement[] {
  const out: HTMLElement[] = [];
  const lines = text.split('\n');
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? '';
    if (line.startsWith('```')) {
      const label = line.slice(3).trim();
      const code: string[] = [];
      for (i++; i < lines.length && !(lines[i] ?? '').startsWith('```'); i++) code.push(lines[i] ?? '');
      i++;
      const shown = label === '' ? 'Text' : `${label.charAt(0).toUpperCase()}${label.slice(1)}`;
      out.push(
        el('div', { 'data-markdown-code': '', 'data-code-card': '', dir: 'ltr' }, [
          el('div', {}, [
            el('div', { 'data-pdf-exclude': '' }),
            el('span', {}, [el('span', {}, [el('bdi', {}, [shown])])]),
            el('div', { 'data-pdf-exclude': '' }, [el('button', { type: 'button', 'aria-label': 'Copy code' }, [el('span', {}, ['Copy code'])])]),
          ]),
          el('pre', {}, [el('code', {}, [code.join('\n')])]),
        ]),
      );
    } else if (line.startsWith('- ')) {
      const items: HTMLElement[] = [];
      for (; i < lines.length && (lines[i] ?? '').startsWith('- '); i++) items.push(el('li', {}, [(lines[i] ?? '').slice(2)]));
      out.push(el('ul', { dir: 'auto' }, items));
    } else if (line.trim() === '') {
      i++;
    } else {
      const para: Array<Node | string> = [];
      for (; i < lines.length && (lines[i] ?? '').trim() !== '' && !(lines[i] ?? '').startsWith('```') && !(lines[i] ?? '').startsWith('- '); i++) {
        if (para.length > 0) para.push(document.createElement('br'));
        para.push(lines[i] ?? '');
      }
      out.push(el('p', { dir: 'auto' }, para));
    }
  }
  return out;
}

export class GrokPage {
  private reply: HTMLElement | null = null;
  private user: HTMLElement | null = null;
  private typed = '';
  private sendBtn: HTMLButtonElement | null = null;

  constructor() {
    document.body.replaceChildren();
    const form = document.createElement('form');
    form.setAttribute('data-composer', '');
    const editor = document.createElement('div');
    editor.setAttribute('data-query-bar-editor', '');
    editor.setAttribute('contenteditable', 'true');
    editor.append(document.createElement('p'));
    form.append(editor);
    document.body.append(form);
    history.replaceState(null, '', '/');
    const ed = proseMirror(editor, (text) => {
      this.typed = text;
      if (text.trim() !== '' && this.sendBtn === null) {
        const b = document.createElement('button');
        b.type = 'button';
        b.setAttribute('data-testid', 'chat-submit');
        b.addEventListener('click', () => this.submit());
        form.append(b);
        this.sendBtn = b;
      }
    });
    this.lines = ed.lines;
    this.editor = editor;
  }

  private readonly lines: string[];
  private readonly editor: HTMLElement;
  /** The user's text is drawn as markdown (`drawGrokMarkdown`), as the site does now, and not as one plain text. */
  markdown = false;
  /** The id of the user row, and of the reply row. */
  userId = '00000000-0000-4000-8000-000000000001';
  replyId = '00000000-0000-4000-8000-000000000002';

  private list(): HTMLElement {
    let l = document.querySelector<HTMLElement>('[data-testid="chat-transcript-scroller"]');
    if (!l) {
      l = document.createElement('div');
      l.setAttribute('data-testid', 'chat-transcript-scroller');
      document.body.prepend(l);
    }
    return l;
  }

  /** A user row; without an id it has no `id` attribute, and without text its text element is not there yet. */
  private userRow(text: string | null, id: string | null): HTMLElement {
    const row = document.createElement('div');
    if (id !== null) row.id = `response-${id}`;
    row.setAttribute('data-user-message-row', '');
    if (text !== null) row.append(this.bubble(text));
    return row;
  }

  private bubble(text: string): HTMLElement {
    const t = document.createElement('span');
    t.setAttribute('data-bubble-text', '');
    if (this.markdown) t.append(...drawGrokMarkdown(text));
    else t.textContent = text;
    return t;
  }

  private replyRow(id: string, markdown: string, done: boolean): HTMLElement {
    const row = document.createElement('div');
    row.id = `response-${id}`;
    const md = document.createElement('div');
    md.setAttribute('data-response-markdown', 'true');
    const mrow = document.createElement('div');
    mrow.setAttribute('data-markdown-row', '');
    mrow.append(this.markdownOf(markdown));
    md.append(mrow);
    row.append(md);
    if (done) row.append(this.footer());
    return row;
  }

  private markdownOf(markdown: string): HTMLElement {
    const box = document.createElement('div');
    if (markdown === '') return box;
    const card = document.createElement('div');
    card.setAttribute('data-markdown-code', '');
    const head = document.createElement('div');
    const bdi = document.createElement('bdi');
    bdi.textContent = 'Galamay';
    head.append(bdi);
    const pre = document.createElement('pre');
    const code = document.createElement('code');
    code.textContent = markdown;
    pre.append(code);
    card.append(head, pre);
    box.append(card);
    return box;
  }

  private footer(): HTMLElement {
    const f = document.createElement('div');
    f.setAttribute('data-testid', 'response-footer-actions');
    return f;
  }

  /** The send button was pressed: the user's row is there and the box is empty. */
  private submit(): void {
    this.submitted = this.typed;
    if (!this.deferUser) this.showUser();
    this.lines.splice(0, this.lines.length, '');
    this.editor.replaceChildren(document.createElement('p'));
    this.sendBtn?.remove();
    this.sendBtn = null;
  }

  /** The page draws the user's row only when `showUser` is called (the address may come first). */
  deferUser = false;
  private submitted = '';

  /** The user's row has no id when it is drawn (the page gives it one with the chat's address). */
  userHasId = true;

  showUser(): void {
    this.user = this.userRow(this.submitted, this.userHasId ? this.userId : null);
    this.list().append(this.user);
  }

  /** Stop shows, and the reply row starts empty. */
  startReply(): void {
    const stop = document.createElement('button');
    stop.setAttribute('data-testid', 'composer-stop');
    document.body.append(stop);
    this.reply = this.replyRow(this.replyId, '', false);
    this.list().append(this.reply);
  }

  /** The reply's text so far. */
  stream(request: string): void {
    const md = this.reply?.querySelector('[data-markdown-row]');
    md?.replaceChildren(this.markdownOf(request));
  }

  /** Stop goes and the footer comes: the done marker. */
  finish(): void {
    document.querySelector('[data-testid="composer-stop"]')?.remove();
    this.reply?.append(this.footer());
  }

  /** The address changes; the page draws something at the same time, as a router does. */
  route(path: string): void {
    history.replaceState(null, '', path);
    const tick = document.createElement('div');
    tick.setAttribute('data-route', path);
    document.body.append(tick);
  }

  /** The page draws both messages again at the address change: same text, new elements (and, with `newIds`, new ids). */
  redraw(newIds: boolean): void {
    if (!this.user || !this.reply) return;
    const text = this.user.querySelector('[data-bubble-text]')?.textContent ?? '';
    const md = this.reply.querySelector('code')?.textContent ?? '';
    const done = this.reply.querySelector('[data-testid="response-footer-actions"]') !== null;
    if (newIds) {
      this.userId = '00000000-0000-4000-8000-000000000011';
      this.replyId = '00000000-0000-4000-8000-000000000012';
    }
    const list = this.list();
    this.user = this.userRow(text, this.userId);
    this.reply = this.replyRow(this.replyId, md, done);
    list.replaceChildren(this.user, this.reply);
  }

  /**
   * What the live trace showed: the address got its chat id and the page drew
   * the user row again as a new element with an id, with no text in it yet
   * (`fillUserText` puts it in), and the reply row again too when `replyToo`.
   */
  drawAgain(replyToo: boolean): void {
    if (!this.user) return;
    this.userId = '00000000-0000-4000-8000-000000000011';
    this.user = this.userRow(null, this.userId);
    const list = this.list();
    if (replyToo && this.reply) {
      const md = this.reply.querySelector('code')?.textContent ?? '';
      const done = this.reply.querySelector('[data-testid="response-footer-actions"]') !== null;
      this.replyId = '00000000-0000-4000-8000-000000000012';
      this.reply = this.replyRow(this.replyId, md, done);
      list.replaceChildren(this.user, this.reply);
    } else {
      list.replaceChildren(this.user, ...(this.reply ? [this.reply] : []));
    }
  }

  /** The page puts the user's text into the row it drew again. */
  fillUserText(): void {
    this.user?.append(this.bubble(this.submitted));
  }

  /** The list of messages is gone from the page (a page that draws its parts again). */
  dropList(): HTMLElement | null {
    const l = document.querySelector<HTMLElement>('[data-testid="chat-transcript-scroller"]');
    l?.remove();
    return l;
  }

  /** The list of messages is back, as it was. */
  restoreList(l: HTMLElement | null): void {
    if (l) document.body.prepend(l);
  }

  /** The page puts a text of its own into the row it drew again (not what was sent). */
  fillUserTextOf(text: string): void {
    this.user?.append(this.bubble(text));
  }

  /** The user opens another existing chat: its own messages take the place of everything, and the address moves. */
  openOtherChat(path: string): void {
    const user = this.userRow('An older question of another chat.', '00000000-0000-4000-8000-000000000091');
    const reply = this.replyRow('00000000-0000-4000-8000-000000000092', 'An older answer of that chat.', true);
    document.querySelector('[data-testid="composer-stop"]')?.remove();
    this.list().replaceChildren(user, reply);
    this.route(path);
  }

  /** The page shows no message at all (its list is drawn empty), and the address moves. */
  empty(path: string): void {
    this.list().replaceChildren();
    document.querySelector('[data-testid="composer-stop"]')?.remove();
    this.route(path);
  }
}

// ---- the page's side of the wire, as main.ts and the background do it --------

export interface Wire {
  k: string;
  chatId: string | null;
  session: string;
  turn?: number;
  text?: string;
}

/** What reached the app, in order. */
export interface Out {
  type: 'chat_ready' | 'user_message' | 'assistant_done';
  chat: string;
  turn?: number;
  text?: string;
}

export class Tab {
  readonly sent: Wire[] = [];
  readonly out: Out[] = [];
  readonly log: string[] = [];
  /** Chats whose delivery record of the instruction block the adapter took back. */
  /** Chats told to have the instruction block. */
  readonly told: string[] = [];
  /** The states the adapter told, in order. */
  readonly states: string[] = [];
  private readonly s = emptyState();
  private t: TabRecord;
  private announcedChat: string | null = null;
  readonly adapter: ChatAdapter;

  /** `provider`: the Grok spec, or a copy of it with something changed. */
  constructor(provider: ProviderSpec = spec) {
    // main.ts: every event goes out with the conversation the page shows at that moment.
    this.adapter = new ChatAdapter(provider, window, {
      onUserMessage: (text, turn) => this.content({ k: 'user_message', ...this.adapter.told(), text, turn }),
      onExpect: (turn) => this.content({ k: 'expect', ...this.adapter.told(), turn }),
      onDone: (r) => this.content({ k: 'assistant_done', ...this.adapter.told(), turn: r.turn, text: r.text }),
      onChatChanged: () => this.content({ k: 'state', ...this.adapter.told() }),
      onInstructionsDelivered: (record) => this.told.push(record.chatId),
      onState: (state) => this.states.push(state),
    });
    const c = this.adapter.conv();
    this.t = {
      tab: 1,
      provider: 'grok',
      state: 'ready',
      chatId: c.chatId,
      session: c.session,
      chat: wireChat(this.s, undefined, 'grok', c),
      live: true,
      instructions: null,
      delivered: {},
      expect: null,
      reported: {},
    };
    this.announce();
    this.adapter.start();
  }

  private announce(): void {
    if (this.announcedChat !== this.t.chat) {
      this.announcedChat = this.t.chat;
      this.out.push({ type: 'chat_ready', chat: this.t.chat });
    }
  }

  /** `follow` in src/background/index.ts. */
  private follow(c: Conv): string {
    const chat = wireChat(this.s, this.t, 'grok', c);
    const changed = chat !== this.t.chat;
    this.t.chatId = c.chatId;
    this.t.session = c.session;
    this.t.chat = chat;
    if (changed) this.announce();
    return chat;
  }

  /** `onContent` in src/background/index.ts, for these messages. */
  private content(m: Wire): void {
    this.sent.push(m);
    switch (m.k) {
      case 'state':
        this.follow(m);
        break;
      case 'user_message': {
        const chat = this.follow(m);
        noteTurn(this.s, chat, m.turn ?? 0);
        this.t.expect = { key: chatKey(m), turn: m.turn ?? 0 };
        this.out.push({ type: 'user_message', chat, ...(m.text !== undefined ? { text: m.text } : {}) });
        break;
      }
      case 'expect': {
        const chat = this.follow(m);
        noteTurn(this.s, chat, m.turn ?? 0);
        this.t.expect = { key: chatKey(m), turn: m.turn ?? 0 };
        break;
      }
      case 'assistant_done': {
        const k = chatKey(m);
        const chat = this.follow(m);
        const turn = m.turn ?? 0;
        if ((this.t.reported[k] ?? 0) >= turn) {
          this.log.push(`turn ${turn} was already reported`);
          return;
        }
        this.t.reported[k] = turn;
        noteTurn(this.s, chat, turn);
        this.out.push({ type: 'assistant_done', chat, turn, ...(m.text !== undefined ? { text: m.text } : {}) });
        break;
      }
    }
  }

  /** The app refuses a reply whose chat is not the last `chat_ready` of the tab. */
  get replies(): Out[] {
    let ready = '';
    const ok: Out[] = [];
    for (const o of this.out) {
      if (o.type === 'chat_ready') ready = o.chat;
      else if (o.type === 'assistant_done' && o.chat === ready) ok.push(o);
    }
    return ok;
  }
}

