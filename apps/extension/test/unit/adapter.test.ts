// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter, PROBLEM_HOLD_MS, type Reply } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import type { AdapterState } from '../../src/shared/protocol.ts';
import { SWITCHED_OFF, chatKey } from '../../src/shared/internal.ts';

/** A tiny provider page with the same structure as test/mock-chat. */
function buildPage(): void {
  document.body.replaceChildren();
  const banners = document.createElement('div');
  banners.id = 'banners';
  const list = document.createElement('main');
  list.id = 'messages';
  const composer = document.createElement('textarea');
  composer.id = 'composer';
  const send = document.createElement('button');
  send.id = 'send';
  const stop = document.createElement('button');
  stop.id = 'stop';
  stop.hidden = true;
  const newChat = document.createElement('button');
  newChat.id = 'new-chat';
  document.body.append(newChat, banners, list, composer, send, stop);
  // The "provider": sends what is in the composer when send is clicked, or on Enter in the composer.
  send.addEventListener('click', pageSend);
  composer.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' || e.shiftKey || !page.enterSends) return;
    e.preventDefault();
    pageSend();
  });
  page.enterSends = true;
  page.render = (t) => t;
  history.replaceState(null, '', '/c/chat1');
}

/** How the test page behaves: whether Enter sends, and how it draws a sent message. */
const page: { enterSends: boolean; render: (text: string) => string } = { enterSends: true, render: (t) => t };

function pageSend(): void {
  const composer = composerEl();
  if (composer.value.trim() === '') return;
  addUser(page.render(composer.value));
  composer.value = '';
}

/** The send button stops working (the page does not take clicks); Enter still works. */
function killSend(): void {
  const send = $('#send');
  send.replaceWith(send.cloneNode(true));
}

/** The user types into the composer and presses Enter. */
function userEnter(text?: string): KeyboardEvent {
  if (text !== undefined) composerEl().value = text;
  const e = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
  composerEl().dispatchEvent(e);
  return e;
}

let nextMsg = 1;

function msgEl(role: 'user' | 'assistant', text: string, id?: string, finished = true): HTMLElement {
  const m = document.createElement('div');
  m.dataset['role'] = role;
  m.dataset['messageId'] = id ?? `h${nextMsg++}`;
  if (role === 'user') {
    m.textContent = text;
    return m;
  }
  const c = document.createElement('div');
  c.className = 'msg-content';
  c.textContent = text;
  m.append(c);
  if (finished) {
    const a = document.createElement('div');
    a.className = 'msg-actions';
    m.append(a);
  }
  return m;
}

/** The page loads `pairs` older question and answer pairs above what it shows. */
function prependHistory(pairs: number, label = 'old'): void {
  const list = $('#messages');
  const els: HTMLElement[] = [];
  for (let i = 0; i < pairs; i++) {
    els.push(msgEl('user', `${label} question ${i}`), msgEl('assistant', `${label} answer ${i}`));
  }
  list.prepend(...els);
}

function $(sel: string): HTMLElement {
  const e = document.querySelector<HTMLElement>(sel);
  if (!e) throw new Error(`missing ${sel}`);
  return e;
}

const composerEl = (): HTMLTextAreaElement => $('#composer') as HTMLTextAreaElement;
const sendEl = (): HTMLButtonElement => $('#send') as HTMLButtonElement;

function addUser(text: string): void {
  const m = document.createElement('div');
  m.dataset['role'] = 'user';
  m.dataset['messageId'] = `u${nextMsg++}`;
  m.textContent = text;
  $('#messages').append(m);
}

function startReply(): HTMLElement {
  $('#stop').hidden = false;
  const m = document.createElement('div');
  m.dataset['role'] = 'assistant';
  m.dataset['messageId'] = `a${nextMsg++}`;
  const c = document.createElement('div');
  c.className = 'msg-content';
  m.append(c);
  $('#messages').append(m);
  return m;
}

function stream(m: HTMLElement, text: string): void {
  const c = m.querySelector('.msg-content');
  if (!c) throw new Error('no content');
  c.replaceChildren();
  const p = document.createElement('p');
  p.textContent = text;
  c.append(p);
}

function finish(m: HTMLElement, opts: { cutoff?: boolean; marker?: boolean } = {}): void {
  $('#stop').hidden = true;
  if (opts.marker !== false) {
    const a = document.createElement('div');
    a.className = 'msg-actions';
    if (opts.cutoff) {
      const b = document.createElement('button');
      b.className = 'continue';
      b.textContent = 'Continue';
      a.append(b);
    }
    m.append(a);
  }
}

function banner(id: string): void {
  const b = document.createElement('div');
  b.id = id;
  $('#banners').replaceChildren(b);
}

/** Lets mutation observer callbacks (microtasks) run. Timers are not advanced. */
async function flush(): Promise<void> {
  for (let i = 0; i < 5; i++) await Promise.resolve();
}

interface Recorder {
  states: AdapterState[];
  done: Reply[];
  users: Array<[string, number]>;
  owns: string[];
  expects: number[];
  streams: string[];
  delivered: string[];
}

/**
 * `trusted`: user input in these tests counts as the user's own. jsdom cannot
 * make trusted events; the browser sets `isTrusted` on real ones.
 */
function makeAdapter(spec: ProviderSpec = mockProvider, opts: { trusted?: boolean } = {}): { a: ChatAdapter; r: Recorder } {
  return makeAdapterFor(spec, opts);
}

function makeAdapterFor(spec: ProviderSpec, opts: { trusted?: boolean } = {}): { a: ChatAdapter; r: Recorder } {
  const r: Recorder = { states: [], done: [], users: [], owns: [], expects: [], streams: [], delivered: [] };
  const a = new ChatAdapter(
    spec,
    window,
    {
      onState: (s) => r.states.push(s),
      onDone: (d) => r.done.push(d),
      onUserMessage: (t, turn, own) => {
        r.users.push([t, turn]);
        if (own === true) r.owns.push(t);
      },
      onExpect: (t) => r.expects.push(t),
      onStream: (_t, text) => r.streams.push(text),
      onInstructionsDelivered: (d) => r.delivered.push(d.chatId),
    },
    opts.trusted ? { isTrusted: () => true } : {},
  );
  a.start();
  return { a, r };
}

const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';

let adapter: ChatAdapter | null = null;

beforeEach(() => {
  vi.useFakeTimers();
  buildPage();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
});

describe('state detection', () => {
  it('is ready on an idle page', () => {
    const { a, r } = makeAdapter();
    adapter = a;
    expect(a.state()).toBe('ready');
    expect(r.states).toEqual(['ready']);
  });

  it.each([
    ['captcha-challenge', 'captcha'],
    ['signin-required', 'signed_out'],
    ['message-cap-banner', 'message_cap'],
    ['needs-user', 'needs_user'],
    ['error-banner', 'error'],
  ] as const)('detects %s as %s and reports the change', async (id, state) => {
    const { a, r } = makeAdapter();
    adapter = a;
    banner(id);
    await flush();
    expect(a.state()).toBe(state);
    expect(r.states.at(-1)).toBe(state);
    $('#banners').replaceChildren();
    await flush();
    expect(r.states.at(-1)).toBe('ready');
  });

  it('a captcha wins over everything else', async () => {
    const { a } = makeAdapter();
    adapter = a;
    startReply();
    banner('captcha-challenge');
    await flush();
    expect(a.state()).toBe('captcha');
  });

  it('ignores hidden banners', async () => {
    const { a } = makeAdapter();
    adapter = a;
    banner('captcha-challenge');
    $('#captcha-challenge').hidden = true;
    await flush();
    expect(a.state()).toBe('ready');
    $('#captcha-challenge').hidden = false;
    $('#captcha-challenge').style.display = 'none';
    await flush();
    expect(a.state()).toBe('ready');
  });

  it('is busy while the stop button is visible', async () => {
    const { a } = makeAdapter();
    adapter = a;
    $('#stop').hidden = false;
    await flush();
    expect(a.state()).toBe('busy');
  });

  it('reports error when the composer or message list is missing (health check)', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    $('#composer').remove();
    await flush();
    // A part missing for a moment is not a problem yet (see PROBLEM_HOLD_MS).
    expect(a.state()).toBe('ready');
    await vi.advanceTimersByTimeAsync(PROBLEM_HOLD_MS);
    expect(a.state()).toBe('error');
    expect(r.states.at(-1)).toBe('error');
  });

  it('reads the chat id from the URL', () => {
    const { a } = makeAdapter();
    adapter = a;
    expect(a.chatId()).toBe('chat1');
    history.replaceState(null, '', '/');
    expect(a.chatId()).toBeNull();
  });
});

describe('send and reply', () => {
  it('types, sends, follows the reply and reports it when done, without any timer', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const result = a.send('[galamay results]\nok');
    await flush();
    await expect(result).resolves.toEqual({ ok: true });
    expect(r.expects).toEqual([1]);
    expect(r.users).toEqual([]); // our own text is not a user message
    expect(a.state()).toBe('busy');

    const m = startReply();
    stream(m, 'Partial');
    await flush();
    stream(m, 'Partial reply.');
    await flush();
    expect(r.streams).toEqual(['Partial', 'Partial reply.']);
    expect(r.done).toEqual([]);
    finish(m);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'Partial reply.', complete: true }]);
    expect(a.state()).toBe('ready');
    // Timers were never advanced: the end of the reply came from DOM mutations and the stop button.
  });

  it('counts turns from the assistant messages before the user message', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    for (let i = 0; i < 2; i++) {
      const res = a.send(`[galamay results] ${i}`);
      await flush();
      await res;
      const m = startReply();
      stream(m, `reply ${i}`);
      finish(m);
      await flush();
    }
    expect(r.done.map((d) => d.turn)).toEqual([1, 2]);
  });

  it('marks a cut-off reply as not complete', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    await (async () => {
      const res = a.send('[galamay] go');
      await flush();
      await res;
    })();
    const m = startReply();
    stream(m, '```galamay\n{"calls":[');
    finish(m, { cutoff: true });
    await flush();
    expect(r.done[0]?.complete).toBe(false);
  });

  it('marks a reply stopped through stop() as not complete', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const res = a.send('[galamay] go');
    await flush();
    await res;
    const m = startReply();
    stream(m, 'half');
    await flush();
    expect(a.stop()).toBe(true);
    finish(m);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'half', complete: false }]);
  });

  it('reports the same reply once even when the page renders it again', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const res = a.send('[galamay] go');
    await flush();
    await res;
    const m = startReply();
    stream(m, 'answer');
    finish(m);
    await flush();
    // Re-render: the whole list is rebuilt with new nodes.
    const list = $('#messages');
    list.replaceChildren(...Array.from(list.children).map((c) => c.cloneNode(true)));
    await flush();
    $('#stop').hidden = false;
    await flush();
    $('#stop').hidden = true;
    await flush();
    expect(r.done).toHaveLength(1);
  });

  it('refuses to send over text the user is typing, and leaves it alone', async () => {
    const { a } = makeAdapter();
    adapter = a;
    composerEl().value = 'my draft';
    await expect(a.send('[galamay] results')).resolves.toEqual({ ok: false, error: 'composer_not_empty' });
    expect(composerEl().value).toBe('my draft');
    expect(document.querySelectorAll('[data-role="user"]')).toHaveLength(0);
  });

  it('refuses to send while the provider is busy or blocked', async () => {
    const { a } = makeAdapter();
    adapter = a;
    $('#stop').hidden = false;
    await flush();
    await expect(a.send('[galamay] x')).resolves.toEqual({ ok: false, error: 'provider_busy' });
    $('#stop').hidden = true;
    banner('signin-required');
    await flush();
    await expect(a.send('[galamay] x')).resolves.toEqual({ ok: false, error: 'provider_signed_out' });
  });

  it('gives up when the provider never takes the message', async () => {
    const { a } = makeAdapter();
    adapter = a;
    // Break the provider: clicking send does nothing.
    const send = $('#send');
    const dead = send.cloneNode(true);
    send.replaceWith(dead);
    const res = a.send('[galamay] x');
    await flush();
    await vi.advanceTimersByTimeAsync(10_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_sent' });
  });

  it('presses send again when the page took the first press without sending (seen on Gemini)', async () => {
    const { a } = makeAdapter();
    adapter = a;
    // The first press does nothing: the text stays in the composer with the button on.
    const send = $('#send');
    let ignored = 0;
    send.addEventListener(
      'click',
      (e) => {
        if (ignored === 0) {
          ignored++;
          e.stopImmediatePropagation();
        }
      },
      true,
    );
    const res = a.send('[galamay results]\nr1');
    await flush();
    expect(composerEl().value).toBe('[galamay results]\nr1');
    await vi.advanceTimersByTimeAsync(2500);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(ignored).toBe(1);
    expect(composerEl().value).toBe('');
  });

  it('send now: the results left in the composer after not_sent go out with one press', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const send = $('#send');
    let presses = 0;
    let dead = true;
    send.addEventListener(
      'click',
      (e) => {
        presses++;
        if (dead) e.stopImmediatePropagation();
      },
      true,
    );
    const res = a.send('[galamay results]\nr3');
    await flush();
    await vi.advanceTimersByTimeAsync(10_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_sent' });
    // Three presses in all, then it stopped; the text is still there for the user.
    expect(presses).toBe(3);
    expect(composerEl().value).toBe('[galamay results]\nr3');
    dead = false;
    expect(a.sendTyped()).toBe(true);
    await flush();
    expect(composerEl().value).toBe('');
    expect(r.expects).toEqual([1]);
    // Nothing of Galamay's is left: nothing to send.
    expect(a.sendTyped()).toBe(false);
  });

  it('does not send when the composer changed between typing and sending', async () => {
    const { a } = makeAdapter();
    adapter = a;
    sendEl().disabled = true; // provider enables it a moment later
    const res = a.send('[galamay] mine');
    await flush();
    composerEl().value = '[galamay] mine plus the user typing';
    sendEl().disabled = false;
    await flush();
    await expect(res).resolves.toEqual({ ok: false, error: 'composer_changed' });
    expect(document.querySelectorAll('[data-role="user"]')).toHaveLength(0);
  });

  it('runs sends one after another', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const first = a.send('[galamay] one');
    const second = a.send('[galamay] two');
    await flush();
    await expect(first).resolves.toEqual({ ok: true });
    await flush();
    // The second waits for the first reply: the page is busy now.
    await expect(second).resolves.toEqual({ ok: false, error: 'provider_busy' });
    expect(r.expects).toEqual([1]);
  });
});

describe('stalls, settle time and restore', () => {
  it('reports needs_user when a reply stops changing, and busy again when it moves', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const res = a.send('[galamay] go');
    await flush();
    await res;
    const m = startReply();
    stream(m, 'thinking');
    await flush();
    await vi.advanceTimersByTimeAsync(mockProvider.stallMs + 10);
    expect(a.state()).toBe('needs_user');
    expect(r.states.at(-1)).toBe('needs_user');
    stream(m, 'thinking more');
    await flush();
    expect(a.state()).toBe('busy');
    finish(m);
    await flush();
    expect(r.done).toHaveLength(1);
    expect(a.state()).toBe('ready');
  });

  it('without a "finished" marker, waits for the settle time after the stop button goes', async () => {
    const spec: ProviderSpec = { ...mockProvider, replyDone: undefined } as unknown as ProviderSpec;
    delete (spec as { replyDone?: string }).replyDone;
    const { a, r } = makeAdapter(spec);
    adapter = a;
    const res = a.send('[galamay] go');
    await flush();
    await res;
    const m = startReply();
    stream(m, 'answer');
    await flush();
    finish(m, { marker: false });
    await flush();
    expect(r.done).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(spec.settleMs + 5);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'answer', complete: true }]);
  });

  it('after a reload, does not report a reply that was already finished on the page', async () => {
    // The page was reloaded: the reply finished meanwhile and is in the DOM.
    addUser('[galamay] go');
    const m = startReply();
    stream(m, 'done while away');
    finish(m);
    const { a, r } = makeAdapter();
    adapter = a;
    expect(r.done).toHaveLength(0); // history is not reported on its own
    a.restore({ instructions: null, delivered: {}, expect: { key: 'chat1', turn: 1 }, reported: {} });
    await flush();
    expect(r.done).toHaveLength(0);
    expect(a.state()).toBe('ready');
  });

  it('after a reload, does not report a finished reply the page renders after the restore', async () => {
    addUser('[galamay] go');
    const { a, r } = makeAdapter();
    adapter = a;
    a.restore({ instructions: null, delivered: {}, expect: { key: 'chat1', turn: 1 }, reported: {} });
    await flush();
    // The page renders its history late, in one go.
    const m = document.createElement('div');
    m.dataset['role'] = 'assistant';
    const c = document.createElement('div');
    c.className = 'msg-content';
    c.textContent = 'history';
    const actions = document.createElement('div');
    actions.className = 'msg-actions';
    m.append(c, actions);
    $('#messages').append(m);
    await flush();
    expect(r.done).toHaveLength(0);
  });

  it('after a reload, reports a reply that was still being written, once it finishes', async () => {
    addUser('[galamay] go');
    const m = startReply();
    stream(m, 'half');
    const { a, r } = makeAdapter();
    adapter = a;
    a.restore({ instructions: null, delivered: {}, expect: { key: 'chat1', turn: 1 }, reported: {} });
    await flush();
    stream(m, 'half and the rest');
    finish(m);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'half and the rest', complete: true }]);
  });

  it('after a reload, does not report a turn that was already reported', async () => {
    addUser('[galamay] go');
    const m = startReply();
    stream(m, 'old');
    finish(m);
    const { a, r } = makeAdapter();
    adapter = a;
    a.restore({ instructions: null, delivered: {}, expect: { key: 'chat1', turn: 1 }, reported: { chat1: 1 } });
    await flush();
    expect(r.done).toHaveLength(0);
  });

  it('ignores an expectation that belongs to another chat', async () => {
    addUser('[galamay] go');
    const m = startReply();
    stream(m, 'x');
    finish(m);
    const { a, r } = makeAdapter();
    adapter = a;
    a.restore({ instructions: null, delivered: {}, expect: { key: 'other', turn: 1 }, reported: {} });
    await flush();
    expect(r.done).toHaveLength(0);
  });

  it('forgets what it waited for when the user switches chats', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const res = a.send('[galamay] go');
    await flush();
    await res;
    history.pushState(null, '', '/c/chat2');
    $('#messages').replaceChildren();
    await flush();
    expect(a.state()).toBe('ready');
    const m = startReply();
    stream(m, 'from another chat');
    finish(m);
    await flush();
    expect(r.done).toHaveLength(0);
  });
});

describe('hostile page', () => {
  it('treats messages that appear without a user action as history, not as user messages', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    addUser('old message rendered late');
    await flush();
    expect(r.users).toEqual([]);
    expect(a.state()).toBe('ready');
  });

  it('ignores synthetic (untrusted) Enter and clicks: no instruction block, no send intent', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    page.enterSends = false;
    a.holdInstructions('[galamay instructions]\nx\n[/galamay instructions]');
    const composer = composerEl();
    composer.value = 'page script text';
    const key = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    composer.dispatchEvent(key);
    expect(key.defaultPrevented).toBe(false);
    expect(composer.value).toBe('page script text');
    $('#send').click(); // untrusted click: the page itself sends
    await flush();
    expect(document.querySelector('[data-role="user"]')?.textContent).toBe('page script text');
    expect(r.users).toEqual([]);
    expect(a.gate.pending('chat1')).not.toBeNull();
  });

  it('survives selectors that the page breaks or invalid selectors in a spec', async () => {
    const spec: ProviderSpec = { ...mockProvider, states: { ...mockProvider.states, captcha: '##not a selector' } };
    const { a } = makeAdapter(spec);
    adapter = a;
    await flush();
    expect(a.state()).toBe('ready');
  });
});

describe('composer kinds', () => {
  it('writes into a contenteditable composer through the browser text insertion', async () => {
    const editor = document.createElement('div');
    editor.id = 'editor';
    editor.setAttribute('contenteditable', 'true');
    document.body.append(editor);
    // jsdom has no editing commands: this one inserts into the editor, as a browser does.
    const exec = vi.fn((cmd: string, _ui?: boolean, value?: string) => {
      if (cmd === 'insertText') editor.textContent = value ?? '';
      if (cmd === 'delete') editor.textContent = '';
      return true;
    });
    Object.defineProperty(document, 'execCommand', { value: exec, configurable: true });
    const send = $('#send');
    const fresh = send.cloneNode(true);
    send.replaceWith(fresh);
    fresh.addEventListener('click', () => {
      addUser(editor.textContent);
      editor.textContent = '';
    });
    const spec: ProviderSpec = { ...mockProvider, composer: { selector: '#editor', kind: 'contenteditable' } };
    const { a, r } = makeAdapter(spec);
    adapter = a;
    try {
      const res = a.send('[galamay] rich editor');
      await flush();
      await expect(res).resolves.toEqual({ ok: true });
      expect(r.expects).toEqual([1]);
      expect(exec).toHaveBeenCalledWith('insertText', false, '[galamay] rich editor');
    } finally {
      Reflect.deleteProperty(document, 'execCommand');
    }
  });

  it('an editor that takes no way of inserting: nothing is written behind its back, nothing is sent', async () => {
    const editor = document.createElement('div');
    editor.id = 'editor';
    editor.setAttribute('contenteditable', 'true');
    document.body.append(editor);
    let clicks = 0;
    const send = $('#send');
    const fresh = send.cloneNode(true);
    send.replaceWith(fresh);
    fresh.addEventListener('click', () => clicks++);
    const spec: ProviderSpec = { ...mockProvider, composer: { selector: '#editor', kind: 'contenteditable' } };
    const { a, r } = makeAdapter(spec);
    adapter = a;
    const res = a.send('[galamay] rich editor');
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_inserted' });
    expect(editor.textContent).toBe('');
    expect(clicks).toBe(0);
    expect(r.expects).toEqual([]);
  });

  it('writes through input events into an editor that keeps its own model', async () => {
    // Like ProseMirror or Lexical: takes edits from beforeinput only, ignores direct DOM writes.
    let model = '';
    const editor = document.createElement('div');
    editor.id = 'editor';
    editor.setAttribute('contenteditable', 'true');
    const render = (): void => {
      editor.replaceChildren(
        ...model.split('\n').map((line) => {
          const p = document.createElement('p');
          p.append(line === '' ? document.createElement('br') : document.createTextNode(line));
          return p;
        }),
      );
    };
    editor.addEventListener('beforeinput', (e) => {
      e.preventDefault();
      model = e.inputType.startsWith('delete') ? '' : (e.data ?? '');
      render();
    });
    editor.addEventListener('input', render);
    render();
    document.body.append(editor);
    const send = $('#send');
    const fresh = send.cloneNode(true);
    send.replaceWith(fresh);
    const sentModels: string[] = [];
    fresh.addEventListener('click', () => {
      if (model.trim() === '') return;
      sentModels.push(model);
      addUser(model);
      model = '';
      render();
    });
    const spec: ProviderSpec = { ...mockProvider, composer: { selector: '#editor', kind: 'contenteditable' } };
    const { a } = makeAdapter(spec);
    adapter = a;
    const text = '[galamay results]\n\n\n  indented line\n\u{1D11E} \u{20BB7}\n\n';
    const res = a.send(text);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(sentModels).toEqual([text]);
  });
});

/** Sends `text` as Galamay and waits for the result. */
async function own(a: ChatAdapter, text: string): Promise<unknown> {
  const res = a.send(text);
  await flush();
  return res;
}

const noIdSpec: ProviderSpec = { ...mockProvider };
delete noIdSpec.messageId;

describe.each([
  ['with message ids', mockProvider],
  ['without message ids', noIdSpec],
] as const)('turn identity (%s)', (_name, spec) => {
  const idSpec = spec;
  const makeAdapter = (s: ProviderSpec = spec, o: { trusted?: boolean } = {}): ReturnType<typeof makeAdapterFor> => makeAdapterFor(s === mockProvider ? spec : s, o);

  it('older history loaded above while a reply streams is not reported as the new turn', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    await expect(own(a, '[galamay results] go')).resolves.toEqual({ ok: true });
    const m = startReply();
    stream(m, 'the new reply');
    await flush();
    prependHistory(2);
    await flush();
    expect(r.done).toEqual([]);
    stream(m, 'the new reply, finished');
    finish(m);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'the new reply, finished', complete: true }]);
    expect(r.users).toEqual([]);
  });

  it('history loaded above before the reply starts: the reply is the one after the message that asked', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    await own(a, '[galamay results] go');
    prependHistory(3);
    await flush();
    expect(r.done).toEqual([]);
    const m = startReply();
    stream(m, 'answer');
    finish(m);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'answer', complete: true }]);
  });

  it('history loaded above is never new and never takes the turn of a later reply', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    await own(a, '[galamay results] one');
    const m1 = startReply();
    stream(m1, 'first');
    finish(m1);
    await flush();
    prependHistory(3);
    await flush();
    expect(r.users).toEqual([]);
    await own(a, '[galamay results] two');
    const m2 = startReply();
    stream(m2, 'second');
    finish(m2);
    await flush();
    expect(r.users).toEqual([]);
    expect(r.done.map((d) => d.text)).toEqual(['first', 'second']);
    const [t1, t2] = r.done.map((d) => d.turn);
    expect(t1).toBe(1);
    expect(t2).toBeGreaterThan(1);
    expect(r.expects).toEqual([t1, t2]);
  });

  it('follows the reply by its message id when the page draws the whole list again with history above', async () => {
    const { a, r } = makeAdapter(idSpec);
    adapter = a;
    await own(a, '[galamay results] go');
    const m = startReply();
    stream(m, 'half');
    await flush();
    // The page rebuilds every message element and loads older ones above.
    const list = $('#messages');
    const rebuilt = Array.from(list.children).map((c) => c.cloneNode(true) as HTMLElement);
    list.replaceChildren(msgEl('user', 'old q'), msgEl('assistant', 'old a'), ...rebuilt);
    await flush();
    const again = rebuilt.at(-1);
    if (!again) throw new Error('no reply');
    stream(again, 'half and the rest');
    finish(again);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'half and the rest', complete: true }]);
    expect(r.users).toEqual([]);
  });

  it('the turn of a reply never comes from a position counted later', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    await own(a, '[galamay results] go');
    expect(r.expects).toEqual([1]);
    prependHistory(5);
    await flush();
    const m = startReply();
    stream(m, 'x');
    finish(m);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'x', complete: true }]);
  });
});

describe.each([
  ['with message ids', mockProvider],
  ['without message ids', noIdSpec],
] as const)('text Galamay typed (%s)', (_name, spec) => {
  const makeAdapter = (s: ProviderSpec = spec, o: { trusted?: boolean } = {}): ReturnType<typeof makeAdapterFor> => makeAdapterFor(s === mockProvider ? spec : s, o);
  it('the user presses Enter while it waits in the composer: counted as that send, typed once, no user message', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    sendEl().disabled = true; // the page enables its button a moment later
    const res = a.send('[galamay results]\nr1');
    await flush();
    expect(composerEl().value).toBe('[galamay results]\nr1');
    const key = userEnter();
    await flush();
    await vi.advanceTimersByTimeAsync(3000);
    await expect(res).resolves.toEqual({ ok: true });
    expect(key.defaultPrevented).toBe(true); // the page's own Enter
    const sent = Array.from(document.querySelectorAll('[data-role="user"]')).map((e) => e.textContent);
    expect(sent).toEqual(['[galamay results]\nr1']); // no block in front, not typed twice
    expect(r.users).toEqual([]);
    expect(r.expects).toEqual([1]);
    expect(r.delivered).toEqual([]);
    const m = startReply();
    stream(m, 'reply');
    finish(m);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'reply', complete: true }]);
  });

  it('results left after not_sent and sent later by the user are not a user message, and the reply is followed', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    killSend();
    const res = a.send('[galamay results]\nr2');
    await flush();
    await vi.advanceTimersByTimeAsync(10_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_sent' });
    expect(composerEl().value).toBe('[galamay results]\nr2');
    userEnter();
    await flush();
    expect(r.users).toEqual([]);
    expect(r.expects).toEqual([1]);
    const m = startReply();
    stream(m, 'late reply');
    finish(m);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'late reply', complete: true }]);
  });

  it('the page sends it a moment after the composer empties: still that send, not not_sent or composer_changed', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    // A page that clears its composer at once and shows the message later.
    const send = $('#send');
    const slow = send.cloneNode(true);
    send.replaceWith(slow);
    slow.addEventListener('click', () => {
      const text = composerEl().value;
      composerEl().value = '';
      setTimeout(() => addUser(text), 2000);
    });
    const res = a.send('[galamay results] slow');
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(r.expects).toEqual([1]);
    expect(r.users).toEqual([]);
  });

  it('Galamay text the user changed before sending is the user message', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    killSend();
    const res = a.send('[galamay results] r3');
    await flush();
    await vi.advanceTimersByTimeAsync(10_000);
    await res;
    userEnter('[galamay results] r3 and my own words');
    await flush();
    expect(r.users).toEqual([['[galamay results] r3 and my own words', 1]]);
  });
});

describe.each([
  ['with message ids', mockProvider],
  ['without message ids', noIdSpec],
] as const)('instruction block delivery (%s)', (_name, spec) => {
  const makeAdapter = (s: ProviderSpec = spec, o: { trusted?: boolean } = {}): ReturnType<typeof makeAdapterFor> => makeAdapterFor(s === mockProvider ? spec : s, o);
  it('counts the block only once the message is seen sent, not on the key press', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    killSend();
    page.enterSends = false;
    userEnter('hello');
    await flush();
    await vi.advanceTimersByTimeAsync(20_000);
    // The page never sent it: the block still goes in front of the next message.
    expect(document.querySelectorAll('[data-role="user"]')).toHaveLength(0);
    expect(r.delivered).toEqual([]);
    expect(a.gate.pending('chat1')).toBe(BLOCK);
  });

  it('counts the block when the message with it appears', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    page.enterSends = false;
    userEnter('hello');
    await flush();
    await vi.advanceTimersByTimeAsync(0);
    await flush();
    expect(document.querySelector('[data-role="user"]')?.textContent).toBe(`${BLOCK}\n\nhello`);
    expect(r.delivered).toEqual(['chat1']);
    expect(r.users).toEqual([['hello', 1]]);
    expect(a.gate.pending('chat1')).toBeNull();
  });

  it('a block typed in a new chat that never went out does not count for the chat opened next', async () => {
    history.replaceState(null, '', '/');
    const { a } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    killSend();
    page.enterSends = false;
    userEnter('hello');
    await flush();
    await vi.advanceTimersByTimeAsync(3000);
    // The user opens an existing chat instead.
    history.pushState(null, '', '/c/other');
    $('#messages').replaceChildren(msgEl('user', 'earlier'), msgEl('assistant', 'earlier answer'));
    await flush();
    expect(a.gate.pending('other')).toBe(BLOCK);
  });

  it('a block sent in a new chat counts for that chat once it gets its id, even after the page draws it again', async () => {
    history.replaceState(null, '', '/');
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    userEnter('hello');
    await flush();
    await vi.advanceTimersByTimeAsync(0);
    await flush();
    expect(document.querySelectorAll('[data-role="user"]')).toHaveLength(1);
    const list = $('#messages');
    list.replaceChildren(...Array.from(list.children).map((c) => c.cloneNode(true)));
    history.replaceState(null, '', '/c/fresh');
    startReply();
    await flush();
    expect(a.gate.pending('fresh')).toBeNull();
    expect(r.delivered).toEqual(['fresh']);
  });

  it('reports a second quick send as well', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    userEnter('one');
    userEnter('two');
    await flush();
    expect(r.users.map(([t]) => t)).toEqual(['one', 'two']);
    const [t1, t2] = r.users.map(([, t]) => t);
    expect(t2).not.toBe(t1);
  });

  it('history loaded within the intent window is not a user message', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    page.enterSends = false;
    killSend();
    userEnter('typed but not sent');
    await flush();
    prependHistory(2);
    await flush();
    expect(r.users).toEqual([]);
  });

  it('a message the page draws differently from what was typed: only the user text is reported', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    page.enterSends = false;
    page.render = (t) => t.replace(/\n+/g, ' '); // the page joins lines
    userEnter('Sort my downloads\nplease');
    await flush();
    await vi.advanceTimersByTimeAsync(0);
    await flush();
    expect(r.users).toEqual([['Sort my downloads\nplease', 1]]);
    expect(r.delivered).toEqual(['chat1']);
  });
});

describe('turns kept across page loads, and replies written again', () => {
  it('a new turn is above every turn the background says was used, even when the page shows fewer replies', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    a.restore({ instructions: null, delivered: {}, expect: null, reported: {}, turns: { chat1: 7 } });
    await own(a, '[galamay results] go');
    expect(r.expects).toEqual([8]);
  });

  it('a regenerated reply is reported again with the turn it replaces, never a new one', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    await own(a, '[galamay results] go');
    const m = startReply();
    stream(m, 'first version');
    finish(m);
    await flush();
    // The user presses the page's own regenerate button: the reply is written anew, no new message.
    m.remove();
    const again = startReply();
    await flush();
    stream(again, 'second version');
    finish(again);
    await flush();
    expect(r.done).toEqual([
      { turn: 1, text: 'first version', complete: true },
      { turn: 1, text: 'second version', complete: true, again: true },
    ]);
    expect(r.users).toEqual([]);
  });

  it('an edited message: the new reply gets the turn of the message it replaced', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    for (const t of ['one', 'two']) {
      await own(a, `[galamay results] ${t}`);
      const m = startReply();
      stream(m, `reply ${t}`);
      finish(m);
      await flush();
    }
    expect(r.done.map((d) => d.turn)).toEqual([1, 2]);
    // The user edits the first message: the page drops it and everything after, and answers the edit.
    $('#messages').replaceChildren(msgEl('user', 'edited first message'));
    const m = startReply();
    await flush();
    stream(m, 'reply to the edit');
    finish(m);
    await flush();
    expect(r.done.at(-1)).toEqual({ turn: 1, text: 'reply to the edit', complete: true, again: true });
    expect(r.users).toEqual([]);
  });

  it('a reply the page writes in a conversation that never went to Galamay is not reported', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    addUser('typed before Galamay was here');
    await flush();
    const m = startReply();
    stream(m, 'x');
    finish(m);
    await flush();
    expect(r.done).toEqual([]);
  });
});

describe('switched off', () => {
  /** The user clicks the page's send button. */
  function userClickSend(text: string): void {
    composerEl().value = text;
    sendEl().dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  }
  const userTexts = (): string[] => Array.from(document.querySelectorAll('[data-role="user"]'), (m) => m.textContent);

  it('Enter, Ctrl+Enter and the send button are the site\'s own: no block, nothing reported', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    a.setActive(false);
    expect(a.active).toBe(false);
    const e = userEnter('hello');
    await flush();
    await vi.advanceTimersByTimeAsync(20_000);
    // The page's own handler sent it as typed; Galamay put nothing in front.
    expect(e.defaultPrevented).toBe(true);
    userClickSend('by the button');
    await flush();
    expect(userTexts()).toEqual(['hello', 'by the button']);
    expect(r.users).toEqual([]);
    expect(r.delivered).toEqual([]);
    expect(a.gate.pending('chat1')).toBe(BLOCK);
  });

  it('where only Ctrl+Enter sends, Ctrl+Enter is the site\'s own too', async () => {
    const { a, r } = makeAdapter({ ...mockProvider, sendKey: 'mod-enter' }, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    a.setActive(false);
    composerEl().value = 'with ctrl';
    composerEl().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true }));
    await flush();
    expect(userTexts()).toEqual(['with ctrl']);
    expect(r.users).toEqual([]);
  });

  it('types nothing: a send is refused in plain words and the composer is left as it was', async () => {
    const { a } = makeAdapter();
    adapter = a;
    a.setActive(false);
    await expect(a.send('[galamay results]\nok')).resolves.toEqual({ ok: false, error: SWITCHED_OFF });
    expect(composerEl().value).toBe('');
    expect(userTexts()).toEqual([]);
    // A send queued before the switch and run after it is refused the same way.
    a.setActive(true);
    const first = a.send('[galamay results]\none');
    const second = a.send('[galamay results]\ntwo');
    a.setActive(false);
    await flush();
    await expect(first).resolves.toEqual({ ok: false, error: SWITCHED_OFF });
    await expect(second).resolves.toEqual({ ok: false, error: SWITCHED_OFF });
    expect(composerEl().value).toBe('');
  });

  it('reads no reply: the reply awaited when switched off is not reported, and the state no longer waits for it', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    await expect(a.send('[galamay results]\nok')).resolves.toEqual({ ok: true });
    expect(r.expects).toEqual([1]);
    a.setActive(false);
    expect(r.states.at(-1)).toBe('ready');
    const m = startReply();
    stream(m, 'Written while off.');
    await flush();
    finish(m);
    await flush();
    await vi.advanceTimersByTimeAsync(120_000);
    expect(r.streams).toEqual([]);
    expect(r.done).toEqual([]);
    // No stall is reported for a page that is off.
    expect(r.states).not.toContain('needs_user');
  });

  it('the stop and new chat actions do nothing to the page', () => {
    const { a } = makeAdapter();
    adapter = a;
    $('#stop').hidden = false;
    let stops = 0;
    $('#stop').addEventListener('click', () => stops++);
    a.setActive(false);
    expect(a.stop()).toBe(false);
    expect(a.newChat()).toBe(false);
    expect(stops).toBe(0);
  });

  it('switched off while the block is being put in front of the user\'s message: that message goes out whole, then the page is let go', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    page.enterSends = false;
    userEnter('hello');
    a.setActive(false); // before the block is in
    await flush();
    await vi.advanceTimersByTimeAsync(0);
    await flush();
    // Nothing half-typed: the message went out with the block, and the composer is empty.
    expect(userTexts()).toEqual([`${BLOCK}\n\nhello`]);
    expect(composerEl().value).toBe('');
    expect(r.users).toEqual([['hello', 1]]);
    expect(r.delivered).toEqual(['chat1']);
    // Then the page is the site's own.
    page.enterSends = true;
    userEnter('after');
    await flush();
    expect(userTexts().at(-1)).toBe('after');
    expect(r.users).toHaveLength(1);
  });

  it('switched off while Galamay types its own message: the message goes out whole, then nothing more is read', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const result = a.send('[galamay results]\nok');
    await Promise.resolve();
    await Promise.resolve();
    a.setActive(false);
    await flush();
    await vi.advanceTimersByTimeAsync(0);
    await flush();
    await expect(result).resolves.toEqual({ ok: true });
    expect(composerEl().value).toBe('');
    expect(userTexts()).toEqual(['[galamay results]\nok']);
    const m = startReply();
    finish(m);
    await flush();
    expect(r.done).toEqual([]);
  });

  it('a message with the block that never shows keeps the page only for the intent window', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.holdInstructions(BLOCK);
    killSend();
    page.enterSends = false;
    userEnter('hello');
    await flush();
    a.setActive(false);
    await vi.advanceTimersByTimeAsync(16_000);
    // Let go: a later message drawn by the page is not matched with it.
    addUser(`${BLOCK}\n\nhello`);
    await flush();
    expect(r.users).toEqual([]);
    expect(r.delivered).toEqual([]);
  });

  it('a page that is off awaits no reply the background still waits for, and reports no stall', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    a.setActive(false);
    a.restore({ instructions: BLOCK, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {} });
    expect(a.state()).toBe('ready');
    const m = startReply();
    stream(m, 'A reply.');
    await flush();
    finish(m);
    await flush();
    await vi.advanceTimersByTimeAsync(300_000);
    expect(r.done).toEqual([]);
    expect(r.states).not.toContain('needs_user');
    // The block from the background is held for when Galamay is on again.
    expect(a.gate.pending('chat1')).toBe(BLOCK);
  });

  it('starts off when the page is told so before anything happens', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    a.setActive(false);
    a.holdInstructions(BLOCK);
    userEnter('hello');
    await flush();
    expect(userTexts()).toEqual(['hello']);
    expect(r.users).toEqual([]);
  });

  describe('on again', () => {
    it('what the page shows is history: messages and replies from while it was off are not reported', async () => {
      const { a, r } = makeAdapter(mockProvider, { trusted: true });
      adapter = a;
      a.setActive(false);
      userEnter('while off');
      const m = startReply();
      stream(m, 'answer while off');
      await flush();
      a.setActive(true);
      finish(m);
      await flush();
      expect(r.users).toEqual([]);
      expect(r.done).toEqual([]);
    });

    it('a chat under way that never got the block gets it in front of the next message, once', async () => {
      const { a, r } = makeAdapter(mockProvider, { trusted: true });
      adapter = a;
      a.holdInstructions(BLOCK);
      a.setActive(false);
      userEnter('normal chat');
      await flush();
      a.setActive(true);
      page.enterSends = false;
      userEnter('now with Galamay');
      await flush();
      await vi.advanceTimersByTimeAsync(0);
      await flush();
      page.enterSends = true;
      userEnter('and again');
      await flush();
      await vi.advanceTimersByTimeAsync(0);
      await flush();
      expect(userTexts()).toEqual(['normal chat', `${BLOCK}\n\nnow with Galamay`, 'and again']);
      expect(r.users.map(([t]) => t)).toEqual(['now with Galamay', 'and again']);
      expect(r.delivered).toEqual(['chat1']);
    });

    it('a chat that got the block before does not get it again', async () => {
      const { a, r } = makeAdapter(mockProvider, { trusted: true });
      adapter = a;
      a.holdInstructions(BLOCK);
      page.enterSends = false;
      userEnter('first');
      await flush();
      await vi.advanceTimersByTimeAsync(0);
      await flush();
      a.setActive(false);
      a.setActive(true);
      page.enterSends = true;
      userEnter('second');
      await flush();
      await vi.advanceTimersByTimeAsync(0);
      await flush();
      expect(userTexts()).toEqual([`${BLOCK}\n\nfirst`, 'second']);
      expect(r.delivered).toEqual(['chat1']);
    });

    it('a chat opened while off is another conversation: it gets the block', async () => {
      const { a, r } = makeAdapter(mockProvider, { trusted: true });
      adapter = a;
      a.holdInstructions(BLOCK);
      page.enterSends = false;
      userEnter('first');
      await flush();
      await vi.advanceTimersByTimeAsync(0);
      await flush();
      const before = a.conv().session;
      a.setActive(false);
      history.pushState(null, '', '/c/chat2');
      $('#messages').replaceChildren(msgEl('user', 'old in chat2'), msgEl('assistant', 'old answer'));
      a.setActive(true);
      expect(a.conv()).toMatchObject({ chatId: 'chat2' });
      expect(a.conv().session).not.toBe(before);
      userEnter('hello chat2');
      await flush();
      await vi.advanceTimersByTimeAsync(0);
      await flush();
      expect(userTexts().at(-1)).toBe(`${BLOCK}\n\nhello chat2`);
      expect(r.delivered).toEqual(['chat1', 'chat2']);
    });

    it('without chat ids: the same conversation still shown keeps its block; another one gets it', async () => {
      history.replaceState(null, '', '/');
      const { a } = makeAdapter(noIdSpec, { trusted: true });
      adapter = a;
      a.holdInstructions(BLOCK);
      page.enterSends = false;
      userEnter('first');
      await flush();
      await vi.advanceTimersByTimeAsync(0);
      await flush();
      expect(a.gate.pending(null)).toBeNull();
      a.setActive(false);
      a.setActive(true);
      expect(a.gate.pending(null)).toBeNull();
      // Off again; the user starts another conversation, which the page draws empty.
      a.setActive(false);
      $('#messages').replaceChildren();
      a.setActive(true);
      expect(a.gate.pending(null)).toBe(BLOCK);
    });

    it('switched on again while it was still finishing its own typing simply goes on', async () => {
      const { a, r } = makeAdapter(mockProvider, { trusted: true });
      adapter = a;
      a.holdInstructions(BLOCK);
      page.enterSends = false;
      userEnter('hello');
      a.setActive(false);
      a.setActive(true);
      await flush();
      await vi.advanceTimersByTimeAsync(0);
      await flush();
      expect(r.users).toEqual([['hello', 1]]);
      const m = startReply();
      stream(m, 'Reply.');
      finish(m);
      await flush();
      expect(r.done).toEqual([{ turn: 1, text: 'Reply.', complete: true }]);
    });
  });
});

describe('say: a message sent as the user', () => {
  /** What the page shows as user messages. */
  const shown = (): string[] => Array.from(document.querySelectorAll('[data-role="user"]'), (e) => e.textContent);

  it('types the text, sends it, and the page detection reports it as the user\'s message', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const res = a.say('Please run the tests again.');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(shown()).toEqual(['Please run the tests again.']);
    expect(r.users).toEqual([['Please run the tests again.', 1]]);
    expect(r.expects).toEqual([]);
    // Not Galamay's own text: nothing of it is waiting to be recognised or sent by hand.
    expect(a.sendTyped()).toBe(false);
    const m = startReply();
    stream(m, 'Done.');
    finish(m);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'Done.', complete: true }]);
  });

  it('for another conversation than the one shown: nothing is typed', async () => {
    const { a } = makeAdapter();
    adapter = a;
    const here = a.conv();
    await expect(a.say('x', { ...here, chatId: 'another' })).resolves.toEqual({ ok: false, error: 'chat_changed' });
    if (here.chatId === null) await expect(a.say('x', { chatId: null, session: 'another' })).resolves.toEqual({ ok: false, error: 'chat_changed' });
    expect(shown()).toEqual([]);
    const res = a.say('for this one', here);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
  });

  it('a text with the [galamay marker is still the user\'s message, not Galamay\'s', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    const res = a.say('[galamay results] typed by the user');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(r.users).toEqual([['[galamay results] typed by the user', 1]]);
    expect(r.expects).toEqual([]);
  });

  it('puts the instruction block in front on the first message, by the rule of a typed one', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    a.holdInstructions(BLOCK);
    const res = a.say('first words');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(shown()).toEqual([`${BLOCK}\n\nfirst words`]);
    // What the user said, as said: the block is not part of it.
    expect(r.users).toEqual([['first words', 1]]);
    expect(r.delivered).toEqual(['chat1']);
    // The second message of the chat gets no second block.
    const m = startReply();
    stream(m, 'ok');
    finish(m);
    await flush();
    const again = a.say('second words');
    await flush();
    await expect(again).resolves.toEqual({ ok: true });
    expect(shown()[1]).toBe('second words');
  });

  it('answers chat_busy at once while the AI is writing, typing nothing', async () => {
    const { a } = makeAdapter();
    adapter = a;
    startReply();
    await flush();
    await expect(a.say('now')).resolves.toEqual({ ok: false, error: 'chat_busy' });
    expect(composerEl().value).toBe('');
    expect(shown()).toEqual([]);
  });

  it('answers chat_busy at once when the message box holds a draft, which stays as it is', async () => {
    const { a } = makeAdapter();
    adapter = a;
    composerEl().value = 'my half-written draft';
    await expect(a.say('now')).resolves.toEqual({ ok: false, error: 'chat_busy' });
    expect(composerEl().value).toBe('my half-written draft');
    expect(shown()).toEqual([]);
  });

  it('types nothing when the page has no message box (the site changed)', async () => {
    const { a } = makeAdapter();
    adapter = a;
    composerEl().remove();
    const res = await a.say('now');
    expect(res.ok).toBe(false);
    expect(shown()).toEqual([]);
  });

  it('takes the text out of the box again and answers not_sent when it was not seen sent', async () => {
    const { a } = makeAdapter();
    adapter = a;
    sendEl().addEventListener('click', (e) => e.stopImmediatePropagation(), true);
    const res = a.say('stuck');
    await flush();
    await vi.advanceTimersByTimeAsync(12_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_sent' });
    expect(composerEl().value).toBe('');
    expect(a.sendTyped()).toBe(false);
  });

  it('leaves a box the user has changed meanwhile as it is', async () => {
    const { a } = makeAdapter();
    adapter = a;
    sendEl().addEventListener('click', (e) => e.stopImmediatePropagation(), true);
    const res = a.say('stuck');
    await flush();
    await vi.advanceTimersByTimeAsync(500);
    composerEl().value = 'stuck, and mine';
    await vi.advanceTimersByTimeAsync(20_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_sent' });
    expect(composerEl().value).toBe('stuck, and mine');
  });

  it('reports the text of a say not seen sent as not the user\'s writing, once', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    const block = (e: Event): void => e.stopImmediatePropagation();
    sendEl().addEventListener('click', block, true);
    const res = a.say('stuck');
    await flush();
    await vi.advanceTimersByTimeAsync(30_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_sent' });
    sendEl().removeEventListener('click', block, true);
    userEnter('stuck');
    await flush();
    expect(r.users.map(([t]) => t)).toEqual(['stuck']);
    expect(r.owns).toEqual(['stuck']);
    userEnter('stuck');
    await flush();
    expect(r.users.map(([t]) => t)).toEqual(['stuck', 'stuck']);
    expect(r.owns).toEqual(['stuck']);
  });

  it('knows its text again when the send button never came and the box would not be emptied', async () => {
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    const button = sendEl();
    button.disabled = true;
    // The site puts the text back when the box is emptied.
    const back = (): void => {
      if (composerEl().value === '') composerEl().value = 'stuck';
    };
    composerEl().addEventListener('input', back);
    const res = a.say('stuck');
    await flush();
    await vi.advanceTimersByTimeAsync(10_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'send_button_unavailable' });
    expect(composerEl().value).toBe('stuck');
    composerEl().removeEventListener('input', back);
    button.disabled = false;
    userEnter('stuck');
    await flush();
    expect(r.users.map(([t]) => t)).toEqual(['stuck']);
    expect(r.owns).toEqual(['stuck']);
  });

  it('answers chat_busy while a message of the user\'s is on its way', async () => {
    const { a } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    // The site takes the message, empties the box and draws it late.
    page.enterSends = false;
    userEnter('mine');
    composerEl().value = '';
    await expect(a.say('now')).resolves.toEqual({ ok: false, error: 'chat_busy' });
    expect(composerEl().value).toBe('');
    addUser('mine');
    const m = startReply();
    stream(m, 'Sure.');
    finish(m);
    await flush();
    page.enterSends = true;
    const res = a.say('now');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
  });

  it('works while Galamay is switched off for the chat: sent as typed, no block, nothing reported', async () => {
    const { a, r } = makeAdapter();
    adapter = a;
    a.holdInstructions(BLOCK);
    a.setActive(false);
    const res = a.say('plain');
    await flush();
    await vi.advanceTimersByTimeAsync(200);
    await expect(res).resolves.toEqual({ ok: true });
    expect(shown()).toEqual(['plain']);
    expect(r.users).toEqual([]);
  });
});

// Seen live on Qwen on 2026-12-23, on a computer at full load: the row came 150 s after the press, together with the finished reply.
describe('a message the page draws minutes after the press', () => {
  /** The user presses Enter; the site empties the box and draws nothing yet. */
  async function pressed(text: string, chat = '/c/chat1', block: string | null = null): Promise<Recorder> {
    history.replaceState(null, '', chat);
    const { a, r } = makeAdapter(mockProvider, { trusted: true });
    adapter = a;
    if (block !== null) a.holdInstructions(block);
    page.enterSends = false;
    killSend();
    userEnter(text);
    await flush();
    await vi.advanceTimersByTimeAsync(0);
    composerEl().value = '';
    await vi.advanceTimersByTimeAsync(150_000);
    return r;
  }
  const lateReply = async (user: string, reply: string): Promise<void> => {
    addUser(user);
    const m = startReply();
    stream(m, reply);
    finish(m);
    await flush();
    await vi.advanceTimersByTimeAsync(20_000);
    await flush();
  };

  it('is still the user\'s message, and the reply drawn with it is read', async () => {
    const r = await pressed('list my files');
    await lateReply('list my files', 'Here they are.');
    expect(r.users).toEqual([['list my files', 1]]);
    expect(r.done.map((d) => d.text)).toEqual(['Here they are.']);
  });

  it('is known in a new chat that got its address meanwhile, by the instruction block it carries', async () => {
    const r = await pressed('list my files', '/', BLOCK);
    history.replaceState(null, '', '/c/fresh');
    await lateReply(`${BLOCK}\n\nlist my files`, 'Here they are.');
    expect(r.users).toEqual([['list my files', 1]]);
    expect(r.delivered).toEqual(['fresh']);
    expect(r.done.map((d) => d.text)).toEqual(['Here they are.']);
  });

  it('is history when the new chat may be another one: the same words, without the block', async () => {
    const r = await pressed('yes', '/');
    history.replaceState(null, '', '/c/older');
    await lateReply('yes', 'An answer from last week.');
    expect(r.users).toEqual([]);
    expect(r.done).toEqual([]);
  });

  it('is history when it reads otherwise, is not the last message, or the chat is another one', async () => {
    const r = await pressed('list my files');
    addUser('list my files');
    addUser('and then?');
    await flush();
    await lateReply('list my files now', 'No.');
    expect(r.users).toEqual([]);
    adapter?.dispose();
    const other = await pressed('open the door');
    history.replaceState(null, '', '/c/chat2');
    await lateReply('open the door', 'No.');
    expect(other.users).toEqual([]);
    expect(other.done).toEqual([]);
  });

  it('is forgotten after ten minutes, is taken once, and holds nothing else up', async () => {
    const r = await pressed('list my files');
    await lateReply('list my files', 'Once.');
    await lateReply('list my files', 'Twice.');
    expect(r.users).toEqual([['list my files', 1]]);
    adapter?.dispose();
    const old = await pressed('open the door');
    // The app may write into the chat meanwhile: the press is no longer on its way.
    let said: unknown = null;
    void adapter?.say('from the app').then((x) => (said = x));
    await flush();
    await vi.advanceTimersByTimeAsync(11 * 60_000);
    expect(said).not.toEqual({ ok: false, error: 'chat_busy' });
    await lateReply('open the door', 'No.');
    expect(old.users).toEqual([]);
  });
});
