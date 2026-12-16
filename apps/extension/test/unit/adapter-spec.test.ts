// @vitest-environment jsdom
/**
 * The provider spec options real chat sites need: how text goes into their
 * editors, how the end of a reply is told, how replies and messages are
 * read, and what the page reports when it cannot be worked with. Each test
 * builds a small page that behaves like the kind of site in question, as
 * recorded on the real sites.
 */
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { ChatAdapter, PROBLEM_HOLD_MS, type Reply } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import type { AdapterState } from '../../src/shared/protocol.ts';

// ---- the page --------------------------------------------------------------

let nextId = 1;

function $(sel: string): HTMLElement {
  const e = document.querySelector<HTMLElement>(sel);
  if (!e) throw new Error(`missing ${sel}`);
  return e;
}

function buildPage(): void {
  document.body.replaceChildren();
  const banners = document.createElement('div');
  banners.id = 'banners';
  const list = document.createElement('main');
  list.id = 'messages';
  const box = document.createElement('form');
  box.id = 'box';
  const send = document.createElement('button');
  send.id = 'send';
  send.type = 'button';
  const stop = document.createElement('button');
  stop.id = 'stop';
  stop.type = 'button';
  stop.hidden = true;
  document.body.append(banners, list, box, send, stop);
  history.replaceState(null, '', '/c/chat1');
}

function addUser(text: string): HTMLElement {
  const m = document.createElement('div');
  m.dataset['role'] = 'user';
  m.dataset['messageId'] = `u${nextId++}`;
  m.textContent = text;
  $('#messages').append(m);
  return m;
}

function startReply(): HTMLElement {
  $('#stop').hidden = false;
  const m = document.createElement('div');
  m.dataset['role'] = 'assistant';
  m.dataset['messageId'] = `a${nextId++}`;
  const c = document.createElement('div');
  c.className = 'msg-content';
  m.append(c);
  $('#messages').append(m);
  return m;
}

function write(m: HTMLElement, text: string): void {
  const c = m.querySelector('.msg-content');
  if (!c) throw new Error('no content');
  const p = document.createElement('p');
  p.textContent = text;
  c.replaceChildren(p);
}

/** The page answers the message waiting and finishes the reply. */
async function answer(): Promise<void> {
  const m = startReply();
  write(m, 'ok');
  $('#stop').hidden = true;
  const actions = document.createElement('div');
  actions.className = 'msg-actions';
  m.append(actions);
  await flush();
}

async function flush(): Promise<void> {
  for (let i = 0; i < 30; i++) await Promise.resolve();
}

// ---- editors ---------------------------------------------------------------

type EditorKind = 'prosemirror' | 'lexical' | 'quill';

interface Editor {
  el: HTMLElement;
  model: string;
  /** What the page sent, in order. */
  sent: string[];
  /** Ways of insertion the page saw, in order. */
  seen: string[];
}

/**
 * A rich editor that keeps its own model and draws it as one paragraph per
 * line, like the recorded sites:
 * - prosemirror (ChatGPT, Grok, Mistral, claude.ai): the browser's text
 *   insertion works, line breaks included; `beforeinput` does nothing.
 * - lexical (Kimi): text insertion loses line breaks; `beforeinput` works.
 * - quill (Gemini): text insertion drops line breaks; a new paragraph works.
 * A paste is taken when `paste` is set; text longer than `attachmentOver`
 * becomes an attachment chip instead of text.
 */
function editor(kind: EditorKind, opts: { paste?: boolean; attachmentOver?: number } = {}): Editor {
  const el = document.createElement('div');
  el.id = 'editor';
  el.setAttribute('contenteditable', 'true');
  const ed: Editor = { el, model: '', sent: [], seen: [] };
  const render = (): void => {
    el.replaceChildren(
      ...ed.model.split('\n').map((line) => {
        const p = document.createElement('p');
        p.append(line === '' ? document.createElement('br') : document.createTextNode(line));
        return p;
      }),
    );
  };
  render();
  const exec = (cmd: string, _ui?: boolean, value?: string): boolean => {
    ed.seen.push(`exec:${cmd}`);
    if (cmd === 'delete') ed.model = '';
    else if (cmd === 'insertText') {
      const v = value ?? '';
      if (kind === 'prosemirror') ed.model = v;
      else if (kind === 'lexical') ed.model = v.replace(/\n/g, '');
      else ed.model += v.replace(/\n/g, '');
    } else if (cmd === 'insertParagraph') {
      if (kind === 'quill') ed.model += '\n';
    } else return false;
    render();
    return true;
  };
  Object.defineProperty(document, 'execCommand', { value: exec, configurable: true });
  el.addEventListener('beforeinput', (e) => {
    ed.seen.push(`beforeinput:${e.inputType}`);
    if (kind !== 'lexical') return;
    e.preventDefault();
    ed.model = e.inputType.startsWith('delete') ? '' : (e.data ?? '');
    render();
  });
  el.addEventListener('paste', (e) => {
    ed.seen.push('paste');
    if (!opts.paste) return;
    e.preventDefault();
    const text = e.clipboardData?.getData('text/plain') ?? '';
    if (opts.attachmentOver !== undefined && text.length > opts.attachmentOver) {
      const chip = document.createElement('div');
      chip.className = 'attachment-chip';
      const remove = document.createElement('button');
      remove.className = 'attachment-remove';
      remove.type = 'button';
      remove.addEventListener('click', () => chip.remove());
      chip.append('Pasted text', remove);
      $('#box').append(chip);
      return;
    }
    ed.model = text;
    render();
  });
  $('#box').append(el);
  $('#send').addEventListener('click', () => {
    if (ed.model.trim() === '' || document.querySelector('.attachment-chip')) return;
    ed.sent.push(ed.model);
    addUser(ed.model);
    ed.model = '';
    render();
  });
  return ed;
}

/** jsdom lacks DataTransfer and a ClipboardEvent that carries data: small stand-ins. */
beforeAll(() => {
  if (!('DataTransfer' in window)) {
    class FakeDataTransfer {
      private readonly items = new Map<string, string>();
      setData(type: string, value: string): void {
        this.items.set(type, value);
      }
      getData(type: string): string {
        return this.items.get(type) ?? '';
      }
    }
    Object.defineProperty(window, 'DataTransfer', { value: FakeDataTransfer, configurable: true });
  }
  class FakeClipboardEvent extends Event {
    readonly clipboardData: DataTransfer | null;
    constructor(type: string, init: ClipboardEventInit = {}) {
      super(type, init);
      this.clipboardData = init.clipboardData ?? null;
    }
  }
  Object.defineProperty(window, 'ClipboardEvent', { value: FakeClipboardEvent, configurable: true });
});

// ---- the adapter -----------------------------------------------------------

interface Recorder {
  states: AdapterState[];
  done: Reply[];
  expects: number[];
  users: Array<[string, number]>;
  blocked: string[];
}

function make(spec: ProviderSpec, trusted = false): { a: ChatAdapter; r: Recorder } {
  const r: Recorder = { states: [], done: [], expects: [], users: [], blocked: [] };
  const a = new ChatAdapter(
    spec,
    window,
    {
      onState: (s) => r.states.push(s),
      onDone: (d) => r.done.push(d),
      onExpect: (t) => r.expects.push(t),
      onUserMessage: (t, turn) => r.users.push([t, turn]),
      onUserSendFailed: (reason) => r.blocked.push(reason),
    },
    trusted ? { isTrusted: () => true } : {},
  );
  a.start();
  current = a;
  return { a, r };
}

let current: ChatAdapter | null = null;

const richSpec = (extra: Partial<ProviderSpec['composer']> = {}): ProviderSpec => ({
  ...mockProvider,
  composer: { selector: '#editor', kind: 'contenteditable', ...extra },
});

const MULTI = '[galamay results]\nfirst line\n\n  indented line\nlast';

beforeEach(() => {
  vi.useFakeTimers();
  buildPage();
});

afterEach(() => {
  current?.dispose();
  current = null;
  Reflect.deleteProperty(document, 'execCommand');
  vi.useRealTimers();
});

// ---- insertion ---------------------------------------------------------------

describe('insertion into rich editors', () => {
  it('ProseMirror kind: the browser text insertion, line breaks kept; no paste is ever tried by default', async () => {
    const ed = editor('prosemirror', { paste: true });
    const { a } = make(richSpec());
    const res = a.send(MULTI);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(ed.sent).toEqual([MULTI]);
    expect(ed.seen).not.toContain('paste');
    expect(ed.seen).not.toContain('beforeinput:insertText');
  });

  it('Lexical kind: text insertion loses the line breaks, so it is undone and the input event is used instead', async () => {
    const ed = editor('lexical');
    const { a } = make(richSpec({ insert: [{ via: 'execCommand' }, { via: 'beforeinput' }] }));
    const res = a.send(MULTI);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(ed.sent).toEqual([MULTI]);
    expect(ed.seen).toContain('exec:insertText');
    expect(ed.seen).toContain('beforeinput:insertText');
  });

  it('Quill kind: one line at a time with a new paragraph between lines', async () => {
    const ed = editor('quill');
    const { a } = make(richSpec({ insert: [{ via: 'lines' }] }));
    const res = a.send(MULTI);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(ed.sent).toEqual([MULTI]);
  });

  it('a paste is used only under its limit; longer text skips it', async () => {
    const ed = editor('lexical', { paste: true });
    const { a } = make(richSpec({ insert: [{ via: 'paste', maxChars: 20 }] }));
    const short = await (async () => {
      const res = a.send('[galamay] short');
      await flush();
      return res;
    })();
    expect(short).toEqual({ ok: true });
    expect(ed.seen.filter((s) => s === 'paste')).toHaveLength(1);
    await answer();
    const long = a.send('[galamay] this text is longer than twenty characters');
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await expect(long).resolves.toEqual({ ok: false, error: 'not_inserted' });
    expect(ed.seen.filter((s) => s === 'paste')).toHaveLength(1);
    expect(ed.sent).toEqual(['[galamay] short']);
  });

  it('a paste limit in UTF-8 bytes counts bytes, not characters', async () => {
    const ed = editor('lexical', { paste: true });
    const { a } = make(richSpec({ insert: [{ via: 'paste', maxBytes: 12 }] }));
    // Six characters, twelve bytes (each is two bytes in UTF-8).
    const res = a.send('éééééé');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    await answer();
    const res2 = a.send('ééééééé');
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await expect(res2).resolves.toEqual({ ok: false, error: 'not_inserted' });
    expect(ed.sent).toEqual(['éééééé']);
  });

  it('text the site turns into an attachment: the attachment is removed, nothing is sent, and it is final', async () => {
    const ed = editor('prosemirror', { paste: true, attachmentOver: 10 });
    const spec = richSpec({
      insert: [{ via: 'paste' }, { via: 'execCommand' }],
      attachment: '.attachment-chip',
      attachmentRemove: '.attachment-remove',
    });
    const { a, r } = make(spec);
    const res = a.send('[galamay results] long enough to become a file');
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await expect(res).resolves.toEqual({ ok: false, error: 'pasted_as_attachment' });
    expect(document.querySelector('.attachment-chip')).toBeNull();
    expect(ed.model).toBe('');
    expect(ed.sent).toEqual([]);
    // Not tried another way after the site made a file of it.
    expect(ed.seen).not.toContain('exec:insertText');
    expect(r.expects).toEqual([]);
  });

  it('refuses to type while an attachment waits in the composer: it would go out with the text', async () => {
    editor('prosemirror');
    const chip = document.createElement('div');
    chip.className = 'attachment-chip';
    $('#box').append(chip);
    const { a } = make(richSpec({ attachment: '.attachment-chip' }));
    await expect(a.send('[galamay] x')).resolves.toEqual({ ok: false, error: 'composer_not_empty' });
  });

  it('a site whose spec has no way to attach takes no file: nothing is typed and the words say so', async () => {
    const ed = editor('prosemirror');
    const spec = { ...richSpec(), attach: 'none' as const };
    const { a } = make(spec);
    const res = a.send('[galamay results] x', null, [new File(['x'], 'a.txt', { type: 'text/plain' })]);
    await flush();
    await expect(res).resolves.toEqual({ ok: false, error: ATTACH_WORDS.notTaken(spec.name, []) });
    expect(ed.sent).toEqual([]);
  });

  it('a textarea gets its value through the element setter and an input event', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    const inputs: string[] = [];
    ta.addEventListener('input', () => inputs.push(ta.value));
    $('#send').addEventListener('click', () => {
      addUser(ta.value);
      ta.value = '';
    });
    const { a } = make({ ...mockProvider });
    const res = a.send(MULTI);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(inputs).toEqual([MULTI]);
  });
});

// ---- send key ------------------------------------------------------------------

describe('send key', () => {
  const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';

  function textareaPage(): HTMLTextAreaElement {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      if (ta.value.trim() === '') return;
      addUser(ta.value);
      ta.value = '';
    });
    return ta;
  }

  it('where Enter is a new line, a plain Enter is not a send: the instruction block is not put in', async () => {
    const ta = textareaPage();
    const { a } = make({ ...mockProvider, sendKey: 'mod-enter' }, true);
    a.holdInstructions(BLOCK);
    ta.value = 'list my files';
    const e = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    ta.dispatchEvent(e);
    await flush();
    expect(e.defaultPrevented).toBe(false);
    expect(ta.value).toBe('list my files');
  });

  it('there, Ctrl+Enter is the send: the block goes in front and the send control is clicked', async () => {
    const ta = textareaPage();
    const { a, r } = make({ ...mockProvider, sendKey: 'mod-enter' }, true);
    a.holdInstructions(BLOCK);
    ta.value = 'list my files';
    const e = new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true });
    ta.dispatchEvent(e);
    await flush();
    await flush();
    expect(e.defaultPrevented).toBe(true);
    expect(r.users).toEqual([['list my files', 1]]);
    expect($('#messages').textContent).toContain('[galamay instructions]');
  });

  it("the user's message is held back, their text put back and the failure told, when the block cannot go in as text", async () => {
    const ed = editor('lexical', { paste: true });
    // Only a short paste works on this page: the user's text fits, the block in front of it does not.
    const { a, r } = make(richSpec({ insert: [{ via: 'paste', maxChars: 20 }] }), true);
    a.holdInstructions(BLOCK);
    ed.model = 'list my files';
    ed.el.replaceChildren(Object.assign(document.createElement('p'), { textContent: 'list my files' }));
    const e = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    ed.el.dispatchEvent(e);
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await flush();
    expect(e.defaultPrevented).toBe(true);
    expect(ed.sent).toEqual([]);
    expect(ed.model).toBe('list my files');
    expect(r.users).toEqual([]);
    expect(r.blocked).toEqual(['not_inserted']);
  });

  it('a block the site turns into an attachment: held back the same way, told as such', async () => {
    const ed = editor('prosemirror', { paste: true, attachmentOver: 20 });
    const spec = richSpec({ insert: [{ via: 'paste' }], attachment: '.attachment-chip', attachmentRemove: '.attachment-remove' });
    const { a, r } = make(spec, true);
    a.holdInstructions(BLOCK);
    ed.model = 'list my files';
    ed.el.replaceChildren(Object.assign(document.createElement('p'), { textContent: 'list my files' }));
    const e = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    ed.el.dispatchEvent(e);
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await flush();
    expect(ed.sent).toEqual([]);
    expect(document.querySelector('.attachment-chip')).toBeNull();
    expect(ed.model).toBe('list my files');
    expect(r.blocked).toEqual(['pasted_as_attachment']);
  });
});

// ---- the end of a reply ----------------------------------------------------------

describe('the end of a reply', () => {
  function runButtonPage(): HTMLButtonElement {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    const run = document.createElement('button');
    run.id = 'run';
    run.type = 'button';
    run.textContent = 'Run Ctrl';
    run.addEventListener('click', () => {
      if (run.textContent.includes('Stop') || ta.value.trim() === '') return;
      addUser(ta.value);
      ta.value = '';
    });
    $('#box').append(run);
    return run;
  }

  const runSpec: ProviderSpec = { ...mockProvider, sendButton: '#run', stopButton: '#run', stopText: '\\bStop\\b' };

  it('one control for send and stop: it is the stop button only while its text says so', async () => {
    const run = runButtonPage();
    const { a, r } = make(runSpec);
    expect(a.state()).toBe('ready');
    const res = a.send('[galamay results]\nok');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    const m = startReply();
    $('#stop').hidden = true;
    run.textContent = 'progress_activity Stop';
    write(m, 'Working');
    await flush();
    expect(a.state()).toBe('busy');
    // While it reads Stop, Galamay never presses it as a send.
    await expect(a.send('[galamay] second')).resolves.toEqual({ ok: false, error: 'provider_busy' });
    run.textContent = 'Run Ctrl';
    const actions = document.createElement('div');
    actions.className = 'msg-actions';
    m.append(actions);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'Working', complete: true }]);
  });

  it('stop() presses the shared control only while it is the stop button', async () => {
    const run = runButtonPage();
    const { a } = make(runSpec);
    let clicks = 0;
    run.addEventListener('click', () => clicks++);
    expect(a.stop()).toBe(false);
    run.textContent = 'Stop';
    await flush();
    expect(a.stop()).toBe(true);
    expect(clicks).toBe(1);
  });

  it('a marker that comes early: the reply ends only after the stop button is gone, the marker is there, and the text is quiet', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      addUser(ta.value);
      ta.value = '';
    });
    const spec: ProviderSpec = { ...mockProvider, replyDone: '.feedback', settleAfterDone: true, settleMs: 3000 };
    const { a, r } = make(spec);
    const res = a.send('[galamay results]\nok');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    const m = startReply();
    write(m, 'The answer');
    await flush();
    $('#stop').hidden = true;
    const fb = document.createElement('div');
    fb.className = 'feedback';
    m.append(fb);
    await flush();
    // The page keeps writing the text out after its marker.
    await vi.advanceTimersByTimeAsync(2000);
    write(m, 'The answer, written out in full.');
    await flush();
    await vi.advanceTimersByTimeAsync(2900);
    expect(r.done).toEqual([]);
    await vi.advanceTimersByTimeAsync(200);
    expect(r.done).toEqual([{ turn: 1, text: 'The answer, written out in full.', complete: true }]);
  });

  it('with settleAfterDone, quiet text without the marker never ends the reply', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      addUser(ta.value);
      ta.value = '';
    });
    const { a, r } = make({ ...mockProvider, replyDone: '.feedback', settleAfterDone: true, settleMs: 500, stallMs: 60_000 });
    await (async () => {
      const res = a.send('[galamay results]\nok');
      await flush();
      return res;
    })();
    const m = startReply();
    write(m, 'Half');
    await flush();
    $('#stop').hidden = true;
    await flush();
    await vi.advanceTimersByTimeAsync(5000);
    expect(r.done).toEqual([]);
  });

  it('the marker may sit outside the reply, in the turn wrapper named by the spec', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      addUser(ta.value);
      ta.value = '';
    });
    const { a, r } = make({ ...mockProvider, replyDone: '.turn-actions', replyDoneScope: '.turn' });
    await (async () => {
      const res = a.send('[galamay results]\nok');
      await flush();
      return res;
    })();
    const turn = document.createElement('section');
    turn.className = 'turn';
    $('#messages').append(turn);
    const m = startReply();
    turn.append(m);
    write(m, 'Reply');
    await flush();
    $('#stop').hidden = true;
    await flush();
    expect(r.done).toEqual([]);
    const actions = document.createElement('div');
    actions.className = 'turn-actions';
    turn.append(actions);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'Reply', complete: true }]);
  });

  it('an end marked only by an attribute is seen when the spec names the attribute', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      addUser(ta.value);
      ta.value = '';
    });
    const { a, r } = make({ ...mockProvider, replyDone: '[data-is-streaming="false"]', observe: ['data-is-streaming'] });
    await (async () => {
      const res = a.send('[galamay results]\nok');
      await flush();
      return res;
    })();
    const m = startReply();
    m.setAttribute('data-is-streaming', 'true');
    write(m, 'Reply');
    $('#stop').hidden = true;
    await flush();
    expect(r.done).toEqual([]);
    m.setAttribute('data-is-streaming', 'false');
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'Reply', complete: true }]);
  });

  it('strict visibility: a stop button kept in the page at zero size is not shown', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    const stop = $('#stop');
    stop.hidden = false;
    let size = 0;
    stop.getBoundingClientRect = () => ({ width: size, height: size, x: 0, y: 0, top: 0, left: 0, right: size, bottom: size, toJSON: () => ({}) });
    const { a } = make({ ...mockProvider, strictVisibility: true });
    await flush();
    expect(a.state()).toBe('ready');
    size = 20;
    stop.setAttribute('class', 'shown');
    await flush();
    expect(a.state()).toBe('busy');
  });

  it('a site that replaces the streaming element with a final one: both are read', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      addUser(ta.value);
      ta.value = '';
    });
    const spec: ProviderSpec = { ...mockProvider, assistantContent: '.final', streamingContent: '.streaming' };
    const streams: string[] = [];
    const r: Reply[] = [];
    const a = new ChatAdapter(spec, window, { onStream: (_t, s) => streams.push(s), onDone: (d) => r.push(d) });
    a.start();
    current = a;
    await (async () => {
      const res = a.send('[galamay results]\nok');
      await flush();
      return res;
    })();
    $('#stop').hidden = false;
    const m = document.createElement('div');
    m.dataset['role'] = 'assistant';
    m.dataset['messageId'] = 'a-final';
    const s = document.createElement('div');
    s.className = 'streaming';
    s.textContent = 'Partial';
    m.append(s);
    $('#messages').append(m);
    await flush();
    const f = document.createElement('div');
    f.className = 'final';
    f.textContent = 'Partial and the rest.';
    s.replaceWith(f);
    const actions = document.createElement('div');
    actions.className = 'msg-actions';
    m.append(actions);
    $('#stop').hidden = true;
    await flush();
    expect(streams).toEqual(['Partial', 'Partial and the rest.']);
    expect(r).toEqual([{ turn: 1, text: 'Partial and the rest.', complete: true }]);
  });

  it('a reply whose content element is not there yet has no text (a header is not the reply)', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      addUser(ta.value);
      ta.value = '';
    });
    const streams: string[] = [];
    const a = new ChatAdapter({ ...mockProvider }, window, { onStream: (_t, s) => streams.push(s) });
    a.start();
    current = a;
    await (async () => {
      const res = a.send('[galamay results]\nok');
      await flush();
      return res;
    })();
    $('#stop').hidden = false;
    const m = document.createElement('div');
    m.dataset['role'] = 'assistant';
    m.textContent = 'Model 5:21 AM';
    $('#messages').append(m);
    await flush();
    expect(streams).toEqual([]);
  });
});

// ---- reading replies -------------------------------------------------------------

describe('reading code blocks in replies', () => {
  it('reads the exact code of a site-drawn block, without its header, with the language from an attribute', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      addUser(ta.value);
      ta.value = '';
    });
    const spec: ProviderSpec = {
      ...mockProvider,
      codeBlock: { block: 'code-card', language: [{ attr: 'data-lang' }] },
    };
    const { a, r } = make(spec);
    await (async () => {
      const res = a.send('[galamay results]\nok');
      await flush();
      return res;
    })();
    const m = startReply();
    const c = m.querySelector('.msg-content');
    if (!c) throw new Error('no content');
    const p = document.createElement('p');
    p.textContent = 'Here:';
    const card = document.createElement('code-card');
    card.setAttribute('data-lang', 'galamay');
    const header = document.createElement('div');
    header.textContent = 'Galamay';
    const pre = document.createElement('pre');
    const code = document.createElement('code');
    const json = '{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/Users/me/Downloads"}}]}';
    const span1 = document.createElement('span');
    span1.textContent = json.slice(0, 10);
    code.append(span1, json.slice(10));
    pre.append(code);
    card.append(header, pre);
    c.append(p, card);
    $('#stop').hidden = true;
    const actions = document.createElement('div');
    actions.className = 'msg-actions';
    m.append(actions);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: `Here:\n\n\`\`\`galamay\n${json}\n\`\`\``, complete: true }]);
  });
});

// ---- identity ----------------------------------------------------------------------

describe('message identity and user text', () => {
  function textareaSend(render: (t: string) => HTMLElement): void {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      $('#messages').append(render(ta.value));
      ta.value = '';
    });
  }

  it('reads user text from the place the spec names, with a hidden label stripped', async () => {
    textareaSend((t) => {
      const m = document.createElement('div');
      m.dataset['role'] = 'user';
      const label = document.createElement('h5');
      label.className = 'sr-label';
      label.textContent = `You said ${t}`;
      const shown = document.createElement('div');
      shown.textContent = 'something drawn differently';
      m.append(label, shown);
      return m;
    });
    const { a, r } = make({ ...mockProvider, userText: { selector: 'h5.sr-label', strip: '^You said\\s*' } });
    const res = a.send('[galamay results]\nok');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(r.expects).toEqual([1]);
  });

  it('a site that draws user messages as markdown: Galamay\'s text is still recognised by its letters', async () => {
    textareaSend((t) => {
      const m = document.createElement('div');
      m.dataset['role'] = 'user';
      // Markdown drawn: the emphasis marks and backticks are gone.
      m.textContent = t.replace(/[*`]/g, '');
      return m;
    });
    const text = '[galamay results]\n**done** with `a_b`';
    const plain = make({ ...mockProvider });
    const res1 = plain.a.send(text);
    await flush();
    await vi.advanceTimersByTimeAsync(11_000);
    await expect(res1).resolves.toEqual({ ok: false, error: 'not_sent' });
    plain.a.dispose();
    $('#messages').replaceChildren();
    const { a, r } = make({ ...mockProvider, ownTextMatch: 'letters' });
    const res2 = a.send(text);
    await flush();
    await expect(res2).resolves.toEqual({ ok: true });
    expect(r.expects).toEqual([1]);
  });

  it('a message id read from inside the message, and a temporary id that counts as none', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    $('#send').addEventListener('click', () => {
      addUser(ta.value);
      ta.value = '';
    });
    const spec: ProviderSpec = { ...mockProvider, messageId: 'id', messageIdFrom: '.body', messageIdTemporary: '^assistant' };
    const { a, r } = make(spec);
    await (async () => {
      const res = a.send('[galamay results]\nok');
      await flush();
      return res;
    })();
    $('#stop').hidden = false;
    const m = document.createElement('div');
    m.dataset['role'] = 'assistant';
    const body = document.createElement('div');
    body.className = 'body msg-content';
    body.id = 'assistant-tmp';
    body.textContent = 'Reply';
    m.append(body);
    $('#messages').append(m);
    await flush();
    // The page draws the reply anew under its real id.
    const m2 = m.cloneNode(true) as HTMLElement;
    const body2 = m2.querySelector('.body');
    if (!body2) throw new Error('no body');
    body2.id = 'r_123';
    m.replaceWith(m2);
    $('#stop').hidden = true;
    const actions = document.createElement('div');
    actions.className = 'msg-actions';
    m2.append(actions);
    await flush();
    expect(r.done).toEqual([{ turn: 1, text: 'Reply', complete: true }]);
  });

  it('a new user message the page has not filled in yet is read once it has its text', async () => {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    const pending: HTMLElement[] = [];
    $('#send').addEventListener('click', () => {
      pending.push(addUser(''));
      ta.value = '';
    });
    const { a, r } = make({ ...mockProvider });
    const res = a.send('[galamay results]\nok');
    await flush();
    expect(pending).toHaveLength(1);
    expect(r.expects).toEqual([]);
    for (const p of pending) p.textContent = '[galamay results]\nok';
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(r.expects).toEqual([1]);
  });
});

// ---- where Galamay works, and page states ------------------------------------------

describe('pages, states and health', () => {
  function textarea(): HTMLTextAreaElement {
    const ta = document.createElement('textarea');
    ta.id = 'composer';
    $('#box').append(ta);
    return ta;
  }

  it('off the chat pages of the site nothing is read or sent, and the page says why', async () => {
    textarea();
    history.replaceState(null, '', '/library');
    const { a, r } = make({ ...mockProvider, paths: '^/c/' });
    expect(a.state()).toBe('error');
    expect(a.problems()).toEqual(['off_route']);
    await expect(a.send('[galamay] x')).resolves.toEqual({ ok: false, error: 'provider_error' });
    history.replaceState(null, '', '/c/chat1');
    addUser('history drawn');
    await flush();
    expect(a.state()).toBe('ready');
    expect(a.problems()).toEqual([]);
    expect(r.states).toEqual(['error', 'ready']);
  });

  it('a bot check or sign-in page told by its address', () => {
    textarea();
    history.replaceState(null, '', '/sorry/index?continue=x');
    const { a } = make({ ...mockProvider, states: { ...mockProvider.states, captchaUrl: '^/sorry/', signedOutUrl: '^/signin' } });
    expect(a.state()).toBe('captcha');
    history.replaceState(null, '', '/signin?next=/');
    expect(a.state()).toBe('signed_out');
  });

  it('a design of the site that is not supported is named, not read', async () => {
    textarea();
    const other = document.createElement('div');
    other.id = 'new-design';
    $('#banners').append(other);
    const { a } = make({ ...mockProvider, states: { ...mockProvider.states, unsupported: '#new-design' } });
    expect(a.state()).toBe('error');
    expect(a.problems()).toEqual(['design']);
    other.remove();
    await flush();
    expect(a.state()).toBe('ready');
  });

  it('names a missing composer or message list, and tells each change even when the state stays error', async () => {
    const ta = textarea();
    const { a, r } = make({ ...mockProvider });
    expect(a.problems()).toEqual([]);
    ta.remove();
    await flush();
    expect(a.problems()).toEqual([]);
    await vi.advanceTimersByTimeAsync(PROBLEM_HOLD_MS);
    expect(a.problems()).toEqual(['composer']);
    $('#messages').remove();
    await flush();
    // Each part is held on its own: the list is not named for the moment yet.
    expect(a.problems()).toEqual(['composer']);
    await vi.advanceTimersByTimeAsync(PROBLEM_HOLD_MS);
    expect(a.problems()).toEqual(['composer', 'messages']);
    expect(r.states).toEqual(['ready', 'error', 'error']);
  });

  describe('a missing part is held before it is reported', () => {
    it('a gap of 300 ms is never reported, in the problems, the state or the trace', async () => {
      const ta = textarea();
      const { a, r } = make({ ...mockProvider });
      ta.remove();
      await flush();
      await vi.advanceTimersByTimeAsync(300);
      expect(a.problems()).toEqual([]);
      expect(a.state()).toBe('ready');
      $('#box').append(ta);
      await flush();
      // Long after the hold time would have ended, it stays quiet: the gap is forgotten, not paused.
      await vi.advanceTimersByTimeAsync(PROBLEM_HOLD_MS * 2);
      expect(a.problems()).toEqual([]);
      expect(r.states).toEqual(['ready']);
      expect(a.traceList().some((e) => e.text.startsWith('problem '))).toBe(false);
    });

    it('two gaps of 1,000 ms with the part back between them are not one long gap', async () => {
      const ta = textarea();
      const { a } = make({ ...mockProvider });
      for (let i = 0; i < 3; i++) {
        ta.remove();
        await flush();
        await vi.advanceTimersByTimeAsync(1000);
        expect(a.problems()).toEqual([]);
        $('#box').append(ta);
        await flush();
        await vi.advanceTimersByTimeAsync(200);
      }
      expect(a.state()).toBe('ready');
    });

    it('a part that stays missing is reported after 1.5 s, with no page change to prompt it, and noted once', async () => {
      const ta = textarea();
      const { a, r } = make({ ...mockProvider });
      ta.remove();
      await flush();
      await vi.advanceTimersByTimeAsync(PROBLEM_HOLD_MS - 1);
      expect(a.problems()).toEqual([]);
      expect(r.states).toEqual(['ready']);
      await vi.advanceTimersByTimeAsync(1);
      expect(a.problems()).toEqual(['composer']);
      expect(a.state()).toBe('error');
      // The state was told by the hold timer itself.
      expect(r.states).toEqual(['ready', 'error']);
      await vi.advanceTimersByTimeAsync(5000);
      expect(a.traceList().filter((e) => e.text === 'problem composer held')).toHaveLength(1);
      // Back again: reported as gone at once, and held again from the start if it goes again.
      $('#box').append(ta);
      await flush();
      expect(a.problems()).toEqual([]);
      expect(a.state()).toBe('ready');
    });

    it('a page that is not a chat page of the site is reported at once', () => {
      textarea();
      history.replaceState(null, '', '/library');
      const { a } = make({ ...mockProvider, paths: '^/c/' });
      expect(a.problems()).toEqual(['off_route']);
      expect(a.state()).toBe('error');
    });

    it('a design that is not supported is reported at once', () => {
      textarea();
      const other = document.createElement('div');
      other.id = 'new-design';
      $('#banners').append(other);
      const { a } = make({ ...mockProvider, states: { ...mockProvider.states, unsupported: '#new-design' } });
      expect(a.problems()).toEqual(['design']);
      expect(a.state()).toBe('error');
    });
  });

  it('a new chat without its message list yet is not a problem', () => {
    textarea();
    $('#messages').remove();
    history.replaceState(null, '', '/');
    const { a } = make({ ...mockProvider });
    expect(a.problems()).toEqual([]);
    expect(a.state()).toBe('ready');
  });
});
