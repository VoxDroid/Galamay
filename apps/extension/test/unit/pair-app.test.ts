// @vitest-environment jsdom
/**
 * The pairing page, whole: what the user can type, that one code is sent
 * once, what each answer says, what a restart of the background or a change
 * of language in the middle leaves on screen, and how the two pages start.
 */
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../src/ui/pair/App.svelte';
import { LANGUAGE_KEY, onLanguageReload, startPageLanguage } from '../../src/shared/language.ts';
import { setLanguage } from '../../src/generated/i18n/tr.ts';
import { PANEL_PORT, type Snapshot } from '../../src/shared/internal.ts';
import type { LinkStatus, PairResult } from '../../src/background/link.ts';
import { all, button, click, one, page, send, words } from './component-fake.svelte.ts';
import { panelBrowser, settle, snapshot, type PanelBrowser } from './panel-world.ts';

let shown: ReturnType<typeof mount> | null = null;

beforeEach(() => {
  vi.useFakeTimers();
  sessionStorage.clear();
});

afterEach(() => {
  close();
  document.body.replaceChildren();
  onLanguageReload(() => Promise.resolve());
  setLanguage('en', {});
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function close(): void {
  if (shown) void unmount(shown);
  shown = null;
  flushSync();
}

async function open(b: PanelBrowser = panelBrowser()): Promise<PanelBrowser> {
  shown = mount(App, { target: document.body });
  await settle();
  return b;
}

const connected: LinkStatus = { kind: 'connected', port: 47615, appVersion: '1.2.3', pathStyle: 'posix' };
const unpaired: LinkStatus = { kind: 'not_paired' };

function show(b: PanelBrowser, link: LinkStatus, more: Partial<Snapshot> = {}): void {
  b.say({ k: 'snapshot', snapshot: snapshot({ link, session: null, ...more }) });
}

async function paired(link: LinkStatus = unpaired): Promise<PanelBrowser> {
  const b = await open();
  show(b, link);
  return b;
}

const field = (): HTMLInputElement => one('pair-code') as HTMLInputElement;

function type(text: string): void {
  field().value = text;
  send(field(), new Event('input', { bubbles: true }));
}

/** Enter in the field: the browser submits the form. */
function enter(): void {
  field().form?.requestSubmit();
  flushSync();
}

function result(b: PanelBrowser, req: number, r: PairResult): void {
  b.say({ k: 'pair_result', req, result: r });
}

const shownResult = (): HTMLElement | null => one('pair-result');

describe('the code', () => {
  it('can be typed again: at once when another app answers, and on request when this browser is paired', async () => {
    const other = await paired({ kind: 'app_not_found', retryInMs: 1000, found: 'other_app' });
    expect(one('pair-code')).not.toBeNull();
    expect(one('pair-another')).toBeNull();
    show(other, { kind: 'app_not_found', retryInMs: 1000, found: 'nothing' } as LinkStatus);
    expect(one('pair-code')).toBeNull();
    show(other, connected);
    expect(one('pair-code')).toBeNull();
    (one('pair-another') as HTMLButtonElement).click();
    flushSync();
    expect(one('pair-another')).toBeNull();
    type('123456');
    expect(other.sent().at(-1)).toMatchObject({ k: 'pair', code: '123456' });
    result(other, 1, { ok: true });
    expect(shownResult()?.dataset['ok']).toBe('true');
    expect(one('pair-code')).toBeNull();
    expect(one('pair-another')).toBeNull();
  });

  it('takes digits only, six at most, and sends itself at the sixth', async () => {
    const b = await paired();
    type('12a 3-4');
    expect(field().value).toBe('1234');
    expect(button('pair-submit').disabled).toBe(true);
    expect(b.sent()).toEqual([]);
    type('123 456 789');
    expect(field().value).toBe('123456');
    expect(b.sent()).toEqual([{ k: 'pair', code: '123456', req: 1 }]);
  });

  it('is not sent before it has six digits, by the button or by Enter', async () => {
    const b = await paired();
    type('12345');
    click('pair-submit');
    enter();
    expect(b.sent()).toEqual([]);
  });

  it.each(['the button', 'Enter'])('is sent once with %s, and nothing more while pairing runs', async (how) => {
    const b = await paired();
    type('123456');
    if (how === 'Enter') enter();
    else click('pair-submit');
    enter();
    click('pair-submit');
    expect(b.sent()).toEqual([{ k: 'pair', code: '123456', req: 1 }]);
    expect(field().disabled).toBe(true);
    expect(button('pair-submit').disabled).toBe(true);
    expect(words('pair-submit')).toBe('Pairing');
  });

  it('can be typed before the background has answered', async () => {
    const b = await open();
    expect(one('link-status')).toBeNull();
    expect(one('unpair')).toBeNull();
    expect(one('no-providers')).toBeNull();
    expect(b.last().name).toBe(PANEL_PORT);
    type('123456');
    enter();
    expect(b.sent()).toEqual([{ k: 'pair', code: '123456', req: 1 }]);
  });
});

describe('the answer', () => {
  async function sent(): Promise<PanelBrowser> {
    const b = await paired();
    type('123456');
    enter();
    return b;
  }

  it('that it paired is said, and the used code is taken out of the field', async () => {
    const b = await sent();
    result(b, 1, { ok: true });
    expect(words('pair-result')).toBe('Paired. Galamay is connected to the app.');
    expect(shownResult()?.dataset['ok']).toBe('true');
    // Paired: there is no code left to type.
    expect(one('pair-code')).toBeNull();
  });

  it.each<[PairResult & { ok: false }, string]>([
    [{ ok: false, reason: 'bad_code', message: '' }, 'code'],
    [{ ok: false, reason: 'pairing_closed', message: '', cause: 'expired' }, 'expired'],
    [{ ok: false, reason: 'not_saved', message: 'Galamay could not save the pairing. Start pairing in the Galamay app again.' }, 'could not save'],
    [{ ok: false, reason: 'error', message: 'odd \u{202E}txt' }, '\\u{202E}'],
  ])('that it failed says why (%o) and keeps what was typed', async (r, said) => {
    const b = await sent();
    result(b, 1, r);
    expect(shownResult()?.getAttribute('role')).toBe('alert');
    expect(shownResult()?.dataset['reason']).toBe(r.reason);
    expect(shownResult()?.dataset['cause']).toBe(r.cause);
    expect(words('pair-result')).toMatch(/^Pairing failed:/);
    expect(words('pair-result')).toContain(said);
    expect(words('pair-result')).not.toContain('\u{202E}');
    expect(field().value).toBe('123456');
    expect(button('pair-submit').disabled).toBe(false);
  });

  it('to an earlier try is not taken for this one', async () => {
    const b = await sent();
    result(b, 1, { ok: false, reason: 'bad_code', message: '' });
    enter();
    expect(shownResult()).toBeNull();
    result(b, 1, { ok: true });
    expect(shownResult()).toBeNull();
    expect(words('pair-submit')).toBe('Pairing');
    result(b, 2, { ok: true });
    expect(shownResult()?.dataset['ok']).toBe('true');
    expect(b.sent().map((m) => (m.k === 'pair' ? m.req : m.k))).toEqual([1, 2]);
  });

  it('never comes when the background stops while pairing: said so, and the user can try again', async () => {
    const b = await sent();
    b.last().drop();
    flushSync();
    expect(shownResult()?.dataset['reason']).toBe('interrupted');
    expect(field().disabled).toBe(false);
    await vi.advanceTimersByTimeAsync(100);
    // The old try is over: a late answer to it changes nothing.
    result(b, 1, { ok: true });
    expect(shownResult()?.dataset['reason']).toBe('interrupted');
    enter();
    expect(b.sent().at(-1)).toEqual({ k: 'pair', code: '123456', req: 3 });
  });

  it('a restart of the background with nothing running says nothing', async () => {
    const b = await paired();
    b.last().drop();
    flushSync();
    expect(shownResult()).toBeNull();
    await vi.advanceTimersByTimeAsync(100);
    expect(b.ports).toHaveLength(2);
  });

  it('says that the app kept a pairing whose last step was cut off', async () => {
    const b = await paired({ ...connected, keptAfterCut: true });
    expect(shownResult()?.dataset['kept']).toBe('true');
    expect(words('pair-result')).toContain('the Galamay app kept the new pairing');
    expect(one('pair-code')).toBeNull();
    show(b, connected);
    expect(shownResult()).toBeNull();
  });
});

describe('a paired browser', () => {
  it.each<[LinkStatus, boolean]>([
    [unpaired, false],
    [{ kind: 'old_pairing' }, false],
    [{ kind: 'connecting' }, true],
    [connected, true],
    [{ kind: 'disconnected', retryInMs: 1000, found: 'nothing' }, true],
  ])('can be forgotten only when there is a pairing (%o)', async (link, offered) => {
    const b = await paired(link);
    expect(one('unpair') !== null).toBe(offered);
    if (!offered) return;
    click('unpair');
    expect(b.sent()).toEqual([{ k: 'unpair' }]);
  });

  it('can try to connect again, once per press', async () => {
    const b = await paired({ kind: 'app_not_found', retryInMs: 3000, found: 'nothing' });
    click('retry');
    expect(b.sent()).toEqual([{ k: 'reconnect' }]);
  });

  it('no longer says "connected" once its pairing was forgotten', async () => {
    const b = await paired();
    type('123456');
    enter();
    result(b, 1, { ok: true });
    show(b, connected);
    click('unpair');
    show(b, unpaired);
    expect(page()).not.toContain('Galamay is connected to the app.');
  });

  it('says so where the build supports no chat site', async () => {
    const b = await paired();
    show(b, connected, { providers: [] });
    expect(words('no-providers')).toBe('This build of Galamay supports no chat site.');
  });

  it('shows Help and About in place of the form, and Back returns', async () => {
    await paired();
    click('open-help');
    expect(one('info-help')).not.toBeNull();
    expect(one('pair-code')).toBeNull();
    click('info-back');
    click('open-about');
    expect(words('about-version')).toBe('9.8.7');
    click('info-back');
    expect(one('pair-code')).not.toBeNull();
  });

  it('closes its connection when the page goes', async () => {
    const b = await paired();
    close();
    expect(b.last().closed).toBe(true);
  });
});

describe('when the app changes the language while pairing', () => {
  /** The page as main.ts starts it: in the app's language, and able to load again. */
  async function inGerman(): Promise<{ b: PanelBrowser; reload: ReturnType<typeof vi.fn>; name(code: string): Promise<void> }> {
    const b = panelBrowser();
    const stored = chrome.storage.local;
    await stored.set({ [LANGUAGE_KEY]: 'de' });
    let tell: (changes: Record<string, unknown>, area: string) => void = () => undefined;
    (chrome.storage.onChanged as unknown as { addListener(l: typeof tell): void }).addListener = (l) => (tell = l);
    vi.stubGlobal('fetch', () => Promise.resolve({ json: () => Promise.resolve({}) }));
    const reload = vi.fn();
    vi.stubGlobal('location', { reload });
    await startPageLanguage();
    return {
      b,
      reload,
      async name(code: string) {
        await stored.set({ [LANGUAGE_KEY]: code });
        tell({ [LANGUAGE_KEY]: {} }, 'local');
        await settle();
      },
    };
  }

  it('waits for the answer, keeps it over the reload and shows it once', async () => {
    const page_ = await inGerman();
    await open(page_.b);
    show(page_.b, unpaired);
    type('123456');
    enter();
    await page_.name('fr');
    expect(page_.reload).not.toHaveBeenCalled();
    result(page_.b, 1, { ok: true });
    await settle();
    expect(page_.reload).toHaveBeenCalledTimes(1);
    // The page as it loads again.
    close();
    document.body.replaceChildren();
    await open(page_.b);
    expect(shownResult()?.dataset['ok']).toBe('true');
    close();
    document.body.replaceChildren();
    await open(page_.b);
    expect(shownResult()).toBeNull();
  });

  it('keeps nothing of a try that failed', async () => {
    const page_ = await inGerman();
    await open(page_.b);
    type('123456');
    enter();
    await page_.name('fr');
    result(page_.b, 1, { ok: false, reason: 'bad_code', message: '' });
    await settle();
    expect(page_.reload).toHaveBeenCalledTimes(1);
    expect(sessionStorage.length).toBe(0);
  });

  it('loads at once when nothing is running', async () => {
    const page_ = await inGerman();
    await open(page_.b);
    await page_.name('fr');
    expect(page_.reload).toHaveBeenCalledTimes(1);
    expect(sessionStorage.length).toBe(0);
  });
});

describe('how the pages start', () => {
  const root = (): void => {
    const div = document.createElement('div');
    div.id = 'app';
    document.body.replaceChildren(div);
  };

  it.each([
    ['pair', () => import('../../src/ui/pair/main.ts'), 'pairing'],
    ['sidepanel', () => import('../../src/ui/sidepanel/main.ts'), 'sidepanel'],
  ] as const)('the %s page is drawn into its root and connects', async (_name, load, id) => {
    vi.useRealTimers();
    vi.resetModules();
    const b = panelBrowser();
    root();
    await load();
    await vi.waitFor(() => expect(b.ports).toHaveLength(1));
    expect(all(id)).toHaveLength(1);
    expect(one(id)?.closest('#app')).not.toBeNull();
  });

  it.each([
    ['pair', () => import('../../src/ui/pair/main.ts')],
    ['sidepanel', () => import('../../src/ui/sidepanel/main.ts')],
  ] as const)('the %s page without a root fails loudly and connects nowhere', async (_name, load) => {
    vi.resetModules();
    const b = panelBrowser();
    await expect(load()).rejects.toThrow('missing #app');
    expect(b.ports).toHaveLength(0);
  });
});
