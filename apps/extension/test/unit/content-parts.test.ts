// @vitest-environment jsdom
/**
 * The rarer moments of the content script's parts: the status chip on a page
 * that fights it or after it is gone, a wait that is overtaken while the
 * message is typed, which chat stays chosen, the record of the instruction
 * block, the hold after a page file, and the script in the page's own world.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CapRetry, type CapRetryPage, type Waiting } from '../../src/content/cap-retry.ts';
import { StatusChip, chipStyles } from '../../src/content/chip.ts';
import { Engagement, WATCH_MS, type EngageTarget } from '../../src/content/engage.ts';
import { CHAT_BUSY, FREE_FOR_MS, sendWhenFree, type HoldResult } from '../../src/content/hold.ts';
import { InstructionGate } from '../../src/content/instructions.ts';
import { PageHold, type HoldPage, type UserRow } from '../../src/content/page-hold.ts';
import { activityText, needsYouWords } from '../../src/shared/activity.ts';
import { ANSWER_EVENT, ASK_EVENT } from '../../src/shared/page-code.ts';

declare const jsdom: { reconfigure(o: { url: string }): void };

const tick = (ms: number): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.documentElement.replaceChildren(document.createElement('head'), document.createElement('body'));
});

/** The closed shadow roots the chip makes. */
function captureRoots(): ShadowRoot[] {
  const roots: ShadowRoot[] = [];
  const attach: unknown = Reflect.get(Element.prototype, 'attachShadow');
  vi.spyOn(Element.prototype, 'attachShadow').mockImplementation(function (this: Element, init: ShadowRootInit) {
    const root = Reflect.apply(attach as (init: ShadowRootInit) => ShadowRoot, this, [init]);
    roots.push(root);
    return root;
  });
  return roots;
}
const inRoot = (roots: ShadowRoot[], sel: string): HTMLElement => {
  const e = roots.at(-1)?.querySelector<HTMLElement>(sel);
  if (!e) throw new Error(`missing ${sel}`);
  return e;
};
const running = (): { kind: 'running'; what: 'command'; since: number } => ({ kind: 'running', what: 'command', since: Date.now() });

describe('the status chip', () => {
  it('draws nothing before there is a word or something to do', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.activity(null);
    chip.redraw();
    chip.siteState('captcha');
    chip.keepClear();
    expect(roots).toEqual([]);
  });

  it('gives no reason of the site before it has a word, only what Galamay does', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.siteState('captcha');
    const a = running();
    chip.activity(a);
    expect(inRoot(roots, '.live').textContent).toBe(activityText(a, Date.now()));
    expect(inRoot(roots, '.live').textContent).not.toBe(needsYouWords('captcha'));
    chip.dispose();
  });

  it('once gone stays gone, whatever the page still reports, and its seconds stop', () => {
    const chip = new StatusChip(window);
    chip.show('working');
    chip.activity(running());
    expect(vi.getTimerCount()).toBe(1);
    chip.dispose();
    expect(vi.getTimerCount()).toBe(0);
    chip.siteState('captcha');
    chip.fileWaiting(true);
    chip.redraw();
    chip.keepClear();
    expect(document.documentElement.querySelectorAll(':scope > div')).toHaveLength(0);
  });

  it('goes back to the usual place when what it stayed off is gone, also with no place of the site\'s own', () => {
    const roots = captureRoots();
    let notice: Element | null = null;
    const chip = new StatusChip(window, { avoid: () => notice });
    chip.show('idle');
    const span = inRoot(roots, '.chip');
    span.getBoundingClientRect = () => new DOMRect(780, 16, 340, 28);
    const banner = document.createElement('div');
    banner.getBoundingClientRect = () => new DOMRect(700, 0, 700, 60);
    notice = banner;
    chip.keepClear();
    expect(span.style.getPropertyValue('--gm-chip-top')).toBe('68px');
    // What is there now is nowhere near it.
    notice = document.createElement('p');
    notice.getBoundingClientRect = () => new DOMRect(0, 500, 100, 20);
    chip.keepClear();
    expect(span.style.getPropertyValue('--gm-chip-top')).toBe('');
    chip.dispose();
  });

  it('has its own styles where the browser gives no constructed sheet', () => {
    const roots = captureRoots();
    vi.stubGlobal('CSSStyleSheet', undefined);
    const chip = new StatusChip(window);
    chip.show('idle');
    expect(roots[0]?.querySelector('style')?.textContent).toBe(chipStyles());
    expect(inRoot(roots, '.word').textContent).toBe('idle');
    chip.dispose();
  });

  it('keeps its word in the system face when its font cannot be loaded', async () => {
    const roots = captureRoots();
    let asked = 0;
    vi.stubGlobal(
      'FontFace',
      class {
        load(): Promise<never> {
          asked++;
          return Promise.reject(new Error('blocked by the page'));
        }
      },
    );
    Object.defineProperty(document, 'fonts', { configurable: true, value: { add: () => undefined } });
    const chip = new StatusChip(window, { fontUrl: 'chrome-extension://x/font.woff2' });
    chip.show('idle');
    await tick(0);
    expect(asked).toBe(1);
    expect(inRoot(roots, '.word').textContent).toBe('idle');
    chip.dispose();
    Reflect.deleteProperty(document, 'fonts');
  });

  it('is not faded out by the end of an animation of one of its parts', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('idle');
    const listen = vi.spyOn(window, 'addEventListener');
    const pointer = (): number => listen.mock.calls.filter(([type]) => type === 'pointermove').length;
    inRoot(roots, '.glyph').dispatchEvent(new Event('animationend', { bubbles: true }));
    expect(pointer()).toBe(0);
    // Its own fade, ending twice, is watched once.
    inRoot(roots, '.chip').dispatchEvent(new Event('animationend'));
    inRoot(roots, '.chip').dispatchEvent(new Event('animationend'));
    expect(pointer()).toBe(1);
    chip.dispose();
  });

  it('stops fighting a page that removes it again and again, and tries again later', async () => {
    const chip = new StatusChip(window);
    chip.show('idle');
    const host = document.documentElement.lastElementChild as HTMLElement;
    let back = 0;
    for (let i = 0; i < 30; i++) {
      host.remove();
      await tick(0);
      if (host.isConnected) back++;
    }
    // Twenty placings in ten seconds, the first one among them.
    expect(back).toBe(19);
    expect(host.isConnected).toBe(false);
    await tick(11_000);
    document.documentElement.append(document.createElement('div'));
    await tick(0);
    expect(host.isConnected).toBe(true);
    chip.dispose();
  });
});

describe('a send again that is overtaken', () => {
  type Stub = CapRetryPage & { sends: number; rule: { afterMs: number; times: number; whileShown: boolean } | null };
  function stub(during: (p: Stub) => void = () => undefined): Stub {
    const p: Stub = {
      sends: 0,
      rule: { afterMs: 20_000, times: 3, whileShown: true },
      capRetry: () => p.rule,
      capSituation: () => 'cap',
      capRetryOffered: () => false,
      pageFileWaiting: () => false,
      send: () => {
        p.sends++;
        during(p);
        return Promise.resolve({ ok: true });
      },
    };
    return p;
  }
  const own = { text: 'results', key: 'k', files: [] };
  function begin(p: CapRetryPage): { c: CapRetry; told: Array<number | null> } {
    const told: Array<number | null> = [];
    const c = new CapRetry(p, { waiting: (w: Waiting | null) => told.push(w?.attempt ?? null) });
    c.sent(own);
    return { c, told };
  }

  it('sends nothing when the page no longer has a short limit by the end of the wait', async () => {
    const p = stub();
    const { c, told } = begin(p);
    // The site drew its page another way meanwhile.
    p.rule = null;
    await tick(100_000);
    expect(p.sends).toBe(0);
    expect(told).toEqual([1, null]);
    expect(c.holding()).toBe(false);
  });

  it.each([
    ['a reply came', (c: CapRetry) => c.replyCame()],
    ['the user wrote', (c: CapRetry) => c.forget()],
  ])('tries no further when %s while the message was being typed', async (_why, happen) => {
    let c: CapRetry | null = null;
    const p = stub(() => {
      if (c !== null) happen(c);
    });
    const made = begin(p);
    c = made.c;
    await tick(500_000);
    expect(p.sends).toBe(1);
    expect(made.told).toEqual([1, null]);
    expect(c.holding()).toBe(false);
  });
});

describe('which chat stays chosen', () => {
  function setup(id: string | null): { e: Engagement; t: EngageTarget & { id: string | null; on: boolean }; told: Array<[boolean, string | null, boolean]> } {
    const t = {
      id,
      on: false,
      offError: '',
      sayOff(words: string) {
        this.offError = words;
      },
      setActive(on: boolean) {
        this.on = on;
      },
      chatId() {
        return this.id;
      },
    };
    const told: Array<[boolean, string | null, boolean]> = [];
    const e = new Engagement(t, window, (on, chatId, remember) => told.push([on, chatId, remember]));
    e.configure('ask', []);
    e.apply();
    return { e, t, told };
  }

  it('a chosen chat shown anew under the same address stays in use', () => {
    const { e, t, told } = setup('c1');
    e.use(true);
    told.length = 0;
    e.chatChanged('c1', 'c1', false);
    expect(t.on).toBe(true);
    expect(told).toEqual([]);
    e.dispose();
  });

  it('keeps one look at the address however often the chat is looked at, and takes no notice of an unchanged one', async () => {
    const { e, t, told } = setup('c1');
    e.apply();
    e.apply();
    expect(vi.getTimerCount()).toBe(1);
    told.length = 0;
    window.dispatchEvent(new Event('popstate'));
    await tick(WATCH_MS * 3);
    expect(told).toEqual([]);
    expect(t.on).toBe(false);
    e.dispose();
    expect(vi.getTimerCount()).toBe(0);
  });
});

const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';
const NEWER = '[galamay instructions]\nUse other tools.\n[/galamay instructions]';

describe('the record of the instruction block', () => {
  it('what this page knows is newer than what the background restores', () => {
    const before = new InstructionGate();
    before.hold(BLOCK);
    const old = before.markDelivered('c1');
    const gate = new InstructionGate();
    gate.hold(NEWER);
    gate.markDelivered('c1');
    gate.restore({ c1: old?.hash ?? '' });
    expect(gate.pending('c1')).toBeNull();
  });

  it('records nothing while there is no block', () => {
    const gate = new InstructionGate();
    expect(gate.markDelivered('c1')).toBeNull();
    gate.hold(BLOCK);
    expect(gate.pending('c1')).toBe(BLOCK);
  });

  it('stays with a new chat that is only looked at again', () => {
    const gate = new InstructionGate();
    gate.hold(BLOCK);
    gate.markDelivered(null);
    expect(gate.chatChanged(null, null)).toBeNull();
    expect(gate.pending(null)).toBeNull();
  });
});

describe('the hold after a page file', () => {
  const row = (text: string, over: { id?: string; key?: string } = {}): UserRow => ({ el: document.createElement('div'), id: over.id ?? null, key: over.key ?? null, text });
  function holding(first: UserRow[]): { hold: PageHold<object>; show: (rows: UserRow[]) => void; page: HoldPage & { read: boolean; looked: number } } {
    let rows = first;
    const page = {
      read: true,
      looked: 0,
      chat: () => 'c1',
      readable: () => page.read,
      rows: () => {
        page.looked++;
        return rows;
      },
      notNew: () => false,
      emptyChat: () => false,
      busy: () => false,
      atEnd: () => true,
    };
    return { hold: new PageHold<object>(page, new Set()), show: (r) => (rows = r), page };
  }

  it('takes a row drawn again under its list key for the old one', () => {
    const { hold, show } = holding([row('hello', { key: 'k1' })]);
    show([row('hello', { key: 'k1' })]);
    expect(hold.check()).toBe(false);
  });

  it.each([
    ['list key', { key: 'k1' }, { key: 'k2' }],
    ['message id', { id: 'm1' }, { id: 'm2' }],
  ])('stays when the last message known is gone and one with another %s reads the same', (_what, was, now) => {
    const { hold, show } = holding([row('hello', was)]);
    show([row('hello', now)]);
    // It may be the one known, drawn again, or a new one: the page cannot tell.
    expect(hold.check()).toBe(false);
  });

  it('reads nothing of a page that is not one Galamay reads', () => {
    const { hold, show, page } = holding([row('hello', { id: 'm1' })]);
    show([row('hello', { id: 'm1' }), row('a new one', { id: 'm2' })]);
    page.read = false;
    const looked = page.looked;
    expect(hold.check()).toBe(false);
    expect(page.looked).toBe(looked);
    page.read = true;
    expect(hold.check()).toBe(true);
  });
});

describe('a send into a busy chat, by itself', () => {
  async function held(second: HoldResult): Promise<HoldResult> {
    const answers: HoldResult[] = [{ ok: false, error: 'provider_busy' }, second];
    const result = sendWhenFree({ send: () => Promise.resolve(answers.shift() ?? second), isFree: () => true, held: () => undefined });
    await tick(FREE_FOR_MS + 1000);
    return result;
  }

  it('gives the second answer as it is when it is not about the chat being busy', async () => {
    expect(await held({ ok: false, error: 'not_sent' })).toEqual({ ok: false, error: 'not_sent' });
  });

  it('answers that the chat is busy when it is busy again at the second try', async () => {
    expect(await held({ ok: false, error: 'composer_changed' })).toEqual({ ok: false, error: CHAT_BUSY });
  });
});

describe('the script in the page\'s own world', () => {
  /** What a box of the site's code answers when asked, with the page at `url`. */
  async function ask(url: string): Promise<string[]> {
    jsdom.reconfigure({ url });
    vi.resetModules();
    const listen = vi.spyOn(document, 'addEventListener');
    await import('../../src/page/code.ts');
    const box = document.createElement('pre');
    box.className = 'qwen-markdown-code';
    Object.assign(box, { __reactFiber$a: { memoizedProps: { token: { type: 'code', text: 'const a = 1;' } } } });
    document.body.append(box);
    const answers: string[] = [];
    box.addEventListener(ANSWER_EVENT, (e) => answers.push(String((e as CustomEvent<unknown>).detail)));
    box.dispatchEvent(new CustomEvent(ASK_EVENT));
    for (const [type, listener, options] of listen.mock.calls) document.removeEventListener(type, listener, options);
    return answers;
  }

  it('answers for a code box on the site that needs it, and listens on no other site', async () => {
    expect(await ask('https://example.com/')).toEqual([]);
    expect(await ask('https://chat.qwen.ai/c/x')).toEqual(['const a = 1;']);
  });
});
