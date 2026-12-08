// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter, type Reply } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import type { AdapterState } from '../../src/shared/protocol.ts';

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
  // The "provider": sends what is in the composer when send is clicked.
  send.addEventListener('click', () => {
    if (composer.value.trim() === '') return;
    addUser(composer.value);
    composer.value = '';
  });
  history.replaceState(null, '', '/c/chat1');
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
  m.textContent = text;
  $('#messages').append(m);
}

function startReply(): HTMLElement {
  $('#stop').hidden = false;
  const m = document.createElement('div');
  m.dataset['role'] = 'assistant';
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
  expects: number[];
  streams: string[];
}

function makeAdapter(spec: ProviderSpec = mockProvider): { a: ChatAdapter; r: Recorder } {
  const r: Recorder = { states: [], done: [], users: [], expects: [], streams: [] };
  const a = new ChatAdapter(spec, window, {
    onState: (s) => r.states.push(s),
    onDone: (d) => r.done.push(d),
    onUserMessage: (t, turn) => r.users.push([t, turn]),
    onExpect: (t) => r.expects.push(t),
    onStream: (_t, text) => r.streams.push(text),
  });
  a.start();
  return { a, r };
}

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
  it('writes into a contenteditable composer', async () => {
    const editor = document.createElement('div');
    editor.id = 'editor';
    editor.setAttribute('contenteditable', 'true');
    document.body.append(editor);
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
    const res = a.send('[galamay] rich editor');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(r.expects).toEqual([1]);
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
