// @vitest-environment jsdom
/**
 * claude.ai, a chat site, against sanitized copies of the pages recorded on
 * 2026-12-09 (test/fixtures/providers/claudeai). Ids are made up.
 */
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { claudeAiProvider as spec } from '../../src/providers/claudeai.ts';
import { $, CALL, ESCAPES, NUMBERS, UNTAGGED, UUID, flush, load, replies, start, stop } from './provider-fixtures.ts';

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

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  Reflect.deleteProperty(document, 'execCommand');
  vi.useRealTimers();
});

describe('claude.ai', () => {
  it('is served on its one origin, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://claude.ai']);
    expect(spec.matches).toEqual(['https://claude.ai/*']);
    expect(spec.name).toBe('claude.ai');
  });

  it.each([
    ['/new', null, true],
    [`/chat/${UUID}`, UUID, true],
    [`/chat/${UUID}?x=1`, UUID, true],
    [`/project/${UUID}`, null, false],
    ['/projects', null, false],
    ['/recents', null, false],
    ['/settings/profile', null, false],
    ['/', null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    load('claudeai', 'finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: the new chat with the usage banner is ready without a turn container, streaming is busy', () => {
    load('claudeai', 'idle', '/new');
    const idle = start(spec).a;
    expect($('[data-testid="notice-region-slot-shift"] [data-cds="Banner"]').textContent).toMatch(/weekly limit/);
    expect(document.querySelector(spec.messageList)).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    load('claudeai', 'streaming', `/chat/${UUID}`);
    expect(start(spec).a.state()).toBe('busy');
    stop();
    load('claudeai', 'finished-galamay', `/chat/${UUID}`);
    expect(start(spec).a.state()).toBe('ready');
  });

  it('reads the galamay block exactly, with its tag; the hidden heading and the actions are not text', () => {
    load('claudeai', 'finished-galamay', `/chat/${UUID}`);
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${CALL}\n\`\`\``]);
  });

  it('reads the escape check, 120 lines kept as br, and an untagged block exactly; the status row is not text', () => {
    load('claudeai', 'finished-plain', `/chat/${UUID}`);
    expect(replies(spec)).toEqual([`\`\`\`json\n${ESCAPES}\n\`\`\``, NUMBERS, UNTAGGED]);
  });

  it('a reply ends with data-is-streaming false, which comes with the final text', async () => {
    load('claudeai', 'streaming', `/chat/${UUID}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: UUID, turn: 1 }, reported: {}, turns: {} });
    await flush();
    const node = $('[data-testid="assistant-message"]');
    // One change: the final text and the attribute. Stop goes a few milliseconds later.
    $('[data-reply-words] .standard-markdown').replaceChildren(
      Object.assign(document.createElement('p'), { textContent: 'Here is the whole answer.' }),
    );
    node.setAttribute('data-is-streaming', 'false');
    await flush();
    expect(done).toEqual([]);
    $('button[data-testid="chat-input-stop"]').remove();
    await flush();
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('a paste is used only up to 4,000 characters: from 4,096 the site makes it an attachment', async () => {
    const pasted: number[] = [];
    // A page where only the paste works, with the recorded threshold.
    const page = (): void => {
      load('claudeai', 'idle', '/new');
      const editor = $('[data-testid="chat-input"]');
      const send = $('button[data-testid="chat-input-send"]') as HTMLButtonElement;
      editor.addEventListener('paste', (e) => {
        e.preventDefault();
        const text = e.clipboardData?.getData('text/plain') ?? '';
        pasted.push(text.length);
        if (text.length >= 4096) {
          const thumb = document.createElement('div');
          thumb.setAttribute('data-testid', 'file-thumbnail');
          editor.parentElement?.append(thumb);
          return;
        }
        editor.replaceChildren(...text.split('\n').map((l) => Object.assign(document.createElement('p'), { textContent: l })));
        send.disabled = false;
      });
      send.addEventListener('click', () => {
        const turn = document.createElement('div');
        turn.setAttribute('data-cds', 'UserMessage');
        turn.setAttribute('data-turn-key', '00000000-0000-4000-8000-000000000001');
        const msg = document.createElement('div');
        msg.setAttribute('data-testid', 'user-message');
        msg.textContent = editor.textContent;
        turn.append(msg);
        document.body.prepend(turn);
        editor.replaceChildren(document.createElement('p'));
        send.disabled = true;
      });
    };
    page();
    const { a } = start(spec);
    const fits = `[galamay results]\n${'x'.repeat(3970)}`;
    const res = a.send(fits);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    stop();
    page();
    const b = start(spec).a;
    const long = b.send(`[galamay results]\n${'x'.repeat(4100)}`);
    await flush();
    await vi.advanceTimersByTimeAsync(3000);
    await expect(long).resolves.toEqual({ ok: false, error: 'not_inserted' });
    // The long text was never pasted, so the site never made an attachment of it.
    expect(pasted).toEqual([fits.length]);
    expect(document.querySelector('[data-testid="file-thumbnail"]')).toBeNull();
  });

  it('a picture in a message already sent is not a file waiting in the message box (read live on 2026-12-25)', () => {
    load('claudeai', 'idle', '/new');
    const { a } = start(spec);
    const thumb = (): HTMLElement => {
      const t = document.createElement('button');
      t.setAttribute('data-testid', 'file-thumbnail');
      return t;
    };
    const row = document.createElement('article');
    row.setAttribute('data-transcript-row', '');
    row.append(thumb());
    document.body.prepend(row);
    expect(a.isFree()).toBe(true);
    // One in the box itself still counts.
    $('[data-testid="chat-input"]').parentElement?.append(thumb());
    expect(a.isFree()).toBe(false);
  });
});
