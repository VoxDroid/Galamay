// @vitest-environment jsdom
/**
 * The ways the adapter puts text and files into a site's message box, where
 * the site does not do what it is asked: an editor that changes the text, one
 * that answers late, a box that goes away, files that are refused. What did
 * not go in as it is never goes out, and nothing of the user's is lost.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import type { ChatAdapter } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { $, adapterFor, addUser, box, el, openPage, sendButton, type Seen } from './adapter-page.ts';

let adapter: ChatAdapter | null = null;
function make(spec: Partial<ProviderSpec> = {}, opts: { trusted?: boolean } = {}): { a: ChatAdapter; seen: Seen } {
  const made = adapterFor(spec, opts);
  adapter = made.a;
  made.a.start();
  return made;
}
const tick = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);
const TEXT = '[galamay results]\nok';
const composer = (more: Partial<ProviderSpec['composer']>): Partial<ProviderSpec> => ({ composer: { ...mockProvider.composer, ...more } });
const texts = (): string[] => [...document.querySelectorAll('[data-role="user"]')].map((m) => m.textContent);

/** jsdom has none of these: what the adapter puts in is kept, and an event carries it. */
class Transfer {
  readonly files: File[] = [];
  readonly items = { add: (f: File): void => void this.files.push(f) };
  private readonly data = new Map<string, string>();
  setData(type: string, value: string): void {
    this.data.set(type, value);
  }
  getData(type: string): string {
    return this.data.get(type) ?? '';
  }
}
class Carrying extends Event {
  readonly clipboardData: Transfer | null;
  readonly dataTransfer: Transfer | null;
  constructor(type: string, init: EventInit & { clipboardData?: Transfer; dataTransfer?: Transfer } = {}) {
    super(type, init);
    this.clipboardData = init.clipboardData ?? null;
    this.dataTransfer = init.dataTransfer ?? null;
  }
}
const carry = (): void => {
  vi.stubGlobal('DataTransfer', Transfer);
  vi.stubGlobal('ClipboardEvent', Carrying);
  vi.stubGlobal('DragEvent', Carrying);
};

/** The message box as a rich editor. `on`: what the editor does with an input event; `exec`: with the browser's editing command. */
function rich(on: { beforeinput?: (e: InputEvent, ed: HTMLElement) => void; paste?: (text: string, ed: HTMLElement, e: Event) => void; exec?: (cmd: string, value: string, ed: HTMLElement) => boolean } = {}): HTMLElement {
  const ed = el('div', { id: 'composer', attrs: { contenteditable: 'true' } });
  $('#composer').replaceWith(ed);
  ed.addEventListener('beforeinput', (e) => on.beforeinput?.(e, ed));
  ed.addEventListener('paste', (e) => on.paste?.((e as unknown as Carrying).clipboardData?.getData('text/plain') ?? '', ed, e));
  if (on.exec) Object.defineProperty(document, 'execCommand', { configurable: true, value: (cmd: string, _ui: boolean, value = '') => on.exec?.(cmd, value, ed) });
  const fresh = el('button', { id: 'send' });
  sendButton().replaceWith(fresh);
  fresh.addEventListener('click', () => {
    if (ed.textContent.trim() === '') return;
    addUser(ed.textContent);
    ed.textContent = '';
  });
  return ed;
}

beforeEach(() => {
  vi.useFakeTimers();
  openPage();
});
afterEach(() => {
  adapter?.dispose();
  adapter = null;
  Reflect.deleteProperty(document, 'execCommand');
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('an editor of the site\'s own', () => {
  it('one that applies a text it took a moment later: it is waited for, and goes out once', async () => {
    rich({
      beforeinput: (e, ed) => {
        e.preventDefault();
        setTimeout(() => (ed.textContent = e.inputType.startsWith('delete') ? '' : (e.data ?? '')), 300);
      },
    });
    const { a } = make();
    const sent = a.send('[galamay] late');
    await tick(3000);
    expect(await sent).toEqual({ ok: true });
    expect(texts()).toEqual(['[galamay] late']);
  });

  it('one that loses a part of the text: it is emptied again and nothing goes out', async () => {
    const ed = rich({
      beforeinput: (e, ed) => {
        e.preventDefault();
        setTimeout(() => (ed.textContent = e.inputType.startsWith('delete') ? '' : (e.data ?? '').slice(0, 5)), 100);
      },
    });
    const { a } = make();
    const sent = a.send('[galamay] late');
    await tick(5000);
    expect(await sent).toEqual({ ok: false, error: 'not_inserted' });
    expect(ed.textContent).toBe('');
    expect(texts()).toEqual([]);
  });

  it('one that loses it by the editing command and takes that command to empty it', async () => {
    const ed = rich({
      exec: (cmd, value, e) => {
        e.textContent = cmd === 'insertText' ? value.slice(0, 5) : '';
        return true;
      },
    });
    const { a } = make();
    const sent = a.send('[galamay] whole');
    await tick(5000);
    expect(await sent).toEqual({ ok: false, error: 'not_inserted' });
    expect(ed.textContent).toBe('');
  });

  it('an editing command that throws, and one the page took away, are ways that did nothing', async () => {
    rich({
      exec: () => {
        throw new Error('no');
      },
    });
    const { a } = make();
    const sent = a.send(TEXT);
    await tick(5000);
    expect(await sent).toEqual({ ok: false, error: 'not_inserted' });
  });

  it('a text pasted into it is waited for; a browser without a paste of its own is passed over', async () => {
    const spec = composer({ insert: [{ via: 'paste' }] });
    rich({
      paste: (text, ed, e) => {
        e.preventDefault();
        setTimeout(() => (ed.textContent = text), 200);
      },
    });
    const { a } = make(spec);
    const none = a.send('[galamay] one');
    await tick(3000);
    expect(await none).toEqual({ ok: false, error: 'not_inserted' });
    carry();
    const sent = a.send('[galamay] two');
    await tick(3000);
    expect(await sent).toEqual({ ok: true });
    expect(texts()).toEqual(['[galamay] two']);
  });

  it('a way that is not for it is passed over, and the next one is used', async () => {
    rich({
      beforeinput: (e, ed) => {
        e.preventDefault();
        ed.textContent = e.data;
      },
    });
    const { a } = make(composer({ insert: [{ via: 'value' }, { via: 'beforeinput' }] }));
    const sent = a.send('[galamay] three');
    await tick(3000);
    expect(await sent).toEqual({ ok: true });
  });
});

describe('a message box that is no editor, or goes away', () => {
  it('a plain element is never written to, and what it holds stays', async () => {
    $('#composer').replaceWith(el('div', { id: 'composer' }));
    const { a } = make();
    const sent = a.send(TEXT);
    await tick(3000);
    expect(await sent).toEqual({ ok: false, error: 'not_inserted' });
    $('#composer').textContent = 'a hint';
    expect(await a.insertPrompt({ name: 'x', text: 'Do it' })).toBe(false);
    expect($('#composer').textContent).toBe('a hint');
  });

  it('a one-line field is written to like a larger one', async () => {
    const line = el('input', { id: 'composer', attrs: { type: 'text' } }) as HTMLInputElement;
    $('#composer').replaceWith(line);
    const typed: string[] = [];
    line.addEventListener('input', () => typed.push(line.value));
    const { a } = make();
    expect(await a.insertPrompt({ name: 'x', text: 'Do it' })).toBe(true);
    expect(typed).toEqual(['Do it']);
  });

  it('it goes away the moment something is typed: nothing went in, and nothing is thrown', async () => {
    const { a } = make(composer({ insert: [{ via: 'value' }, { via: 'value' }] }));
    const gone = box();
    gone.addEventListener('input', () => gone.remove());
    const sent = a.send(TEXT);
    await tick(3000);
    expect(await sent).toEqual({ ok: false, error: 'not_inserted' });
  });

  it('it goes away with the user\'s words in it: there is nothing to put them back into', async () => {
    const { a } = make();
    box().value = 'my words';
    const gone = box();
    gone.addEventListener('input', () => gone.remove());
    expect(await a.insertPrompt({ name: 'x', text: 'Do it' })).toBe(false);
  });

  it('one that always says something else is tried once, and left', async () => {
    const { a } = make(composer({ insert: [{ via: 'value' }, { via: 'value' }] }));
    let changes = 0;
    box().addEventListener('input', () => {
      changes++;
      box().value = 'locked';
    });
    const sent = a.send(TEXT);
    await tick(3000);
    expect(await sent).toEqual({ ok: false, error: 'not_inserted' });
    // The text, the emptying after it, and the last emptying.
    expect(changes).toBe(3);
    expect(texts()).toEqual([]);
  });
});

describe('a site that makes a file of a text', () => {
  /** Every text of more than `max` characters becomes a card. */
  const cards = (max: number, remove: boolean): void => {
    box().addEventListener('input', () => {
      if (box().value.length <= max) return;
      const card = el('div', { class: 'card' });
      if (remove) {
        const b = el('button', { class: 'gone' });
        b.addEventListener('click', () => card.remove());
        card.append(b);
      }
      $('#banners').append(card);
      box().value = '';
    });
  };

  it('without a control to take it out: nothing is sent, and it is said', async () => {
    const { a } = make(composer({ attachment: '.card' }));
    cards(5, false);
    const sent = a.send(TEXT);
    await tick(3000);
    expect(await sent).toEqual({ ok: false, error: 'pasted_as_attachment' });
    expect(texts()).toEqual([]);
  });

  it('the same for a message sent as the user', async () => {
    const { a, seen } = make(composer({ attachment: '.card', attachmentRemove: '.gone' }));
    cards(5, true);
    const said = a.say('good morning');
    await tick(3000);
    expect(await said).toEqual({ ok: false, error: 'pasted_as_attachment' });
    expect(document.querySelector('.card')).toBeNull();
    expect(seen.users).toEqual([]);
  });

  it('the user\'s own words cannot be put back either: no card of them stays', async () => {
    const { a } = make(composer({ attachment: '.card', attachmentRemove: '.gone' }));
    box().value = 'my own words';
    cards(5, true);
    const put = a.insertPrompt({ name: 'x', text: 'Do it well' });
    await tick(5000);
    expect(await put).toBe(false);
    expect(document.querySelector('.card')).toBeNull();
  });
});

describe('a send that takes another way', () => {
  it('the user presses Enter while Galamay waits for the send button: it went out once', async () => {
    const { a } = make();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(500);
    box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    expect(texts()).toEqual([TEXT]);
  });

  it('the same for a message sent as the user', async () => {
    const { a, seen } = make();
    sendButton().disabled = true;
    const said = a.say('good morning');
    await tick(500);
    box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await tick(500);
    expect(await said).toEqual({ ok: true });
    expect(seen.users).toEqual(['good morning']);
  });

  it.each([
    ['results', (a: ChatAdapter) => a.send(TEXT), TEXT],
    ['a message sent as the user', (a: ChatAdapter) => a.say('good morning'), 'good morning'],
  ])('the site takes %s by itself and draws it late', async (_, start, text) => {
    const { a } = make();
    sendButton().disabled = true;
    const sent = start(a);
    await tick(500);
    // Taken: the box is empty, and the site shows that it writes. The row comes 20 seconds later.
    box().value = '';
    $('#stop').hidden = false;
    await tick(20_000);
    addUser(text);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
  });

  it('more texts than it keeps in mind that were never seen sent: the newest are still known', async () => {
    openPage(() => undefined);
    const { a, seen } = make();
    for (let i = 0; i < 22; i++) {
      const sent = a.send(`[galamay results]\n${i}`);
      await tick(12_000);
      expect(await sent).toEqual({ ok: false, error: 'not_sent' });
    }
    addUser('[galamay results]\n21');
    await tick(500);
    // Known as Galamay's own: never reported as the user's.
    expect(seen.users).toEqual([]);
    expect(a.traceList().some((t) => t.text.startsWith('user_claimed'))).toBe(true);
  });
});

describe('files, by the way the site is known to take', () => {
  const file = (name = 'a.txt'): File => new File(['x'], name);
  const spec = (more: Partial<Exclude<ProviderSpec['attach'], string>>): Partial<ProviderSpec> => ({ attach: { via: ['input'], added: '.file', remove: '.file button', verified: true, ...more } });
  /** The site shows a card for each file it was given. */
  const show = (files: readonly File[]): void => {
    for (const f of files) {
      const card = el('div', { class: 'file', text: f.name });
      const b = el('button');
      b.addEventListener('click', () => card.remove());
      card.append(b);
      $('#banners').append(card);
    }
  };
  const picker = (type = 'file'): HTMLInputElement => {
    const input = el('input', { id: 'picker', attrs: { type } }) as HTMLInputElement;
    // jsdom takes only a list of its own making.
    let files: File[] = [];
    Object.defineProperty(input, 'files', { get: () => files, set: (v: File[]) => (files = v) });
    input.addEventListener('change', () => show(files));
    document.body.append(input);
    return input;
  };
  beforeEach(carry);

  it('its file field: the files go in, then the text, and both go out once', async () => {
    picker();
    const { a } = make(spec({ input: '#picker' }));
    const out: string[] = [];
    sendButton().addEventListener('click', () => {
      out.push([...document.querySelectorAll('.file')].map((f) => f.textContent).join());
      $('#banners').replaceChildren();
    });
    const sent = a.send(TEXT, 'k', [file('a.txt'), file('b.txt')]);
    await tick(3000);
    expect(await sent).toEqual({ ok: true });
    expect(out).toEqual(['a.txt,b.txt']);
    expect(texts()).toEqual([TEXT]);
  });

  it('a drop on the message box', async () => {
    const { a } = make(spec({ via: ['drop'] }));
    const types: string[] = [];
    for (const type of ['dragenter', 'dragover', 'drop']) box().addEventListener(type, (e) => {
      types.push(type);
      if (type === 'drop') show((e as unknown as Carrying).dataTransfer?.files ?? []);
    });
    const failed = a.attachForUser([file()]);
    await tick(1000);
    expect(await failed).toBeNull();
    expect(types).toEqual(['dragenter', 'dragover', 'drop']);
  });

  it.each<[string, () => void, string | undefined]>([
    ['the site names none', () => undefined, undefined],
    ['it is not on the page', () => undefined, '#picker'],
    ['it is no field for files', () => void picker('text'), '#picker'],
  ])('no file field when %s: the next way is used', async (_, prepare, input) => {
    prepare();
    const { a } = make(spec({ via: ['input', 'paste'], ...(input !== undefined ? { input } : {}) }));
    box().addEventListener('paste', (e) => show((e as unknown as Carrying).clipboardData?.files ?? []));
    const failed = a.attachForUser([file()]);
    await tick(1000);
    expect(await failed).toBeNull();
    expect(document.querySelectorAll('.file')).toHaveLength(1);
  });

  it('the site refuses it: said with the site\'s refusal, no other way is tried, and nothing is typed', async () => {
    const { a } = make(spec({ via: ['paste', 'drop'], refused: '.refused' }));
    const drop = vi.fn();
    box().addEventListener('drop', drop);
    box().addEventListener('paste', () => $('#banners').append(el('div', { class: 'refused', text: 'Too large' })));
    const sent = a.send(TEXT, 'k', [file()]);
    await tick(3000);
    expect(await sent).toEqual({ ok: false, error: ATTACH_WORDS.refused(mockProvider.name, 'the site showed its refusal') });
    expect(drop).not.toHaveBeenCalled();
    expect(box().value).toBe('');
  });

  it('a file next to the user\'s own words that no way takes: the words stay', async () => {
    const { a } = make(spec({ via: ['paste'], waitMs: 500 }));
    box().value = 'look at this';
    const failed = a.attachForUser([file()]);
    await tick(60_000);
    expect(await failed).toEqual(expect.any(String));
    expect(box().value).toBe('look at this');
    expect(a.pageFileWaiting()).toBe(false);
  });

  it('is not begun while Galamay types, or with a file there', async () => {
    const { a } = make(spec({ via: ['paste'] }));
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    expect(await a.attachForUser([file()])).toBe(ATTACH_WORDS.typing);
    await tick(5000);
    await sent;
    show([file()]);
    expect(await a.attachForUser([file()])).toBe(ATTACH_WORDS.held);
  });
});
