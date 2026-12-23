/**
 * A tiny chat page for tests of the adapter (src/content/adapter.ts), with
 * the structure of test/mock-chat: what is typed goes out on the send button,
 * and the test writes the replies.
 */
import { ChatAdapter, type Reply } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import type { AdapterState } from '../../src/shared/protocol.ts';

let next = 1;

export function $(sel: string): HTMLElement {
  const e = document.querySelector<HTMLElement>(sel);
  if (!e) throw new Error(`missing ${sel}`);
  return e;
}
export const box = (): HTMLTextAreaElement => $('#composer') as HTMLTextAreaElement;
export const sendButton = (): HTMLButtonElement => $('#send') as HTMLButtonElement;

export function el(tag: string, props: { id?: string; class?: string; text?: string; attrs?: Record<string, string> } = {}, ...children: Node[]): HTMLElement {
  const e = document.createElement(tag);
  if (props.id !== undefined) e.id = props.id;
  if (props.class !== undefined) e.className = props.class;
  if (props.text !== undefined) e.textContent = props.text;
  for (const [k, v] of Object.entries(props.attrs ?? {})) e.setAttribute(k, v);
  e.append(...children);
  return e;
}

export function addUser(text: string, id = `u${next++}`): HTMLElement {
  const m = el('div', { text, attrs: { 'data-role': 'user', 'data-message-id': id } });
  $('#messages').append(m);
  return m;
}

/** Opens the page anew. `onSend`: what the site does with a text sent, else it is drawn as a message. */
export function openPage(onSend: (text: string) => void = addUser): void {
  document.body.replaceChildren(el('button', { id: 'new-chat' }), el('div', { id: 'banners' }), el('main', { id: 'messages' }), el('textarea', { id: 'composer' }), el('button', { id: 'send' }), el('button', { id: 'stop' }));
  $('#stop').hidden = true;
  const take = (): void => {
    const text = box().value;
    if (text.trim() === '') return;
    box().value = '';
    onSend(text);
  };
  sendButton().addEventListener('click', take);
  box().addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' || e.defaultPrevented) return;
    e.preventDefault();
    take();
  });
  history.replaceState(null, '', '/c/chat1');
}

export function startReply(text = ''): HTMLElement {
  $('#stop').hidden = false;
  const m = el('div', { attrs: { 'data-role': 'assistant', 'data-message-id': `a${next++}` } }, el('div', { class: 'msg-content', text }));
  $('#messages').append(m);
  return m;
}
export function finishReply(m: HTMLElement): void {
  $('#stop').hidden = true;
  m.append(el('div', { class: 'msg-actions' }));
}
export const reply = (text: string): void => finishReply(startReply(text));

export interface Seen {
  states: AdapterState[];
  done: Reply[];
  users: string[];
  files: boolean[];
  failed: string[];
  /** Each change of the conversation, as it was told: from, to, and whether what was sent goes with it. */
  chats: Array<[string | null, string | null, boolean]>;
  expects: number[];
  /** Chats told to have the instruction block. */
  delivered: string[];
}

export function adapterFor(spec: Partial<ProviderSpec> = {}, opts: { trusted?: boolean } = {}): { a: ChatAdapter; seen: Seen } {
  const seen: Seen = { states: [], done: [], users: [], files: [], failed: [], chats: [], expects: [], delivered: [] };
  const a = new ChatAdapter(
    { ...mockProvider, ...spec },
    window,
    {
      onState: (s) => seen.states.push(s),
      onDone: (d) => seen.done.push(d),
      onUserMessage: (t) => seen.users.push(t),
      onPageFile: (on) => seen.files.push(on),
      onUserSendFailed: (why) => seen.failed.push(why),
      onChatChanged: (from, to, carried) => seen.chats.push([from, to, carried]),
      onExpect: (turn) => seen.expects.push(turn),
      onInstructionsDelivered: (record) => seen.delivered.push(record.chatId),
    },
    opts.trusted === true ? { isTrusted: () => true } : {},
  );
  return { a, seen };
}
