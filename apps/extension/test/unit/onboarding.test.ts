// @vitest-environment jsdom
/**
 * The first minutes: the pairing page that opens after an install, what it
 * says once paired, a chat tab opened before Galamay was installed, and the
 * panel away from a chat.
 */
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Pair from '../../src/ui/pair/App.svelte';
import Panel from '../../src/ui/sidepanel/App.svelte';
import NoChat from '../../src/ui/components/NoChat.svelte';
import { defaultSettings, type Snapshot } from '../../src/shared/internal.ts';
import type { LinkStatus } from '../../src/background/link.ts';
import { all, click, one, page, send, show, clear, words } from './component-fake.svelte.ts';
import { panelBrowser, settle, snapshot, tab, task, type BrowserOptions, type PanelBrowser } from './panel-world.ts';

let shown: ReturnType<typeof mount> | null = null;

beforeEach(() => {
  vi.useFakeTimers();
  sessionStorage.clear();
});
afterEach(() => {
  if (shown) void unmount(shown);
  shown = null;
  clear();
  history.replaceState(null, '', '/');
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const program = { at: 0, list: [{ id: 'p1', command: 'npm run dev', running: true, state: 'running', started_at: 0, running_ms: 1 }] };
const connected: LinkStatus = { kind: 'connected', port: 47615, appVersion: '1.2.3', pathStyle: 'posix' };
const providers: Snapshot['providers'] = [
  { id: 'mock', name: 'Mock chat' },
  ...['a', 'b', 'c', 'd', 'e', 'f', 'g'].map((id) => ({ id, name: `Site ${id}`, url: `https://${id}.example/new` })),
];

async function open(app: typeof Pair | typeof Panel, opts: BrowserOptions = {}): Promise<PanelBrowser> {
  const b = panelBrowser(opts);
  shown = mount(app, { target: document.body });
  await settle();
  return b;
}
const say = (b: PanelBrowser, more: Partial<Snapshot>): void => b.say({ k: 'snapshot', snapshot: snapshot({ providers, ...more }) });
const field = (): HTMLInputElement => one('pair-code') as HTMLInputElement;
const type = (text: string): void => {
  field().value = text;
  send(field(), new Event('input', { bubbles: true }));
};

describe('the pairing page', () => {
  it('has the code box in focus, and says only where the code is', async () => {
    const b = await open(Pair);
    say(b, { link: { kind: 'not_paired' } });
    expect(document.activeElement).toBe(field());
    expect(page()).toContain('Galamay shows a code. Type it here.');
    expect(page()).not.toContain('Settings');
    expect(one('works')).toBeNull();
  });

  it('has the focus back after a code that did not pair', async () => {
    const b = await open(Pair);
    say(b, { link: { kind: 'not_paired' } });
    type('123456');
    field().blur();
    b.say({ k: 'pair_result', req: 1, result: { ok: false, reason: 'bad_code', message: '' } });
    await settle();
    expect(document.activeElement).toBe(field());
  });

  it('says where Galamay works once paired, lets it be changed, and opens a new chat on up to six sites', async () => {
    const b = await open(Pair);
    say(b, { link: connected });
    expect(words('works')).toContain('Galamay works in every new message on these sites.');
    expect(all('open-site').map((e) => e.dataset['site'])).toEqual(['a', 'b', 'c', 'd', 'e', 'f']);
    click('open-site', 1);
    expect(b.create).toHaveBeenCalledExactlyOnceWith({ url: 'https://b.example/new' });
    expect(one('mode-every')).toBeNull();
    click('change-works');
    (one('mode-ask') as HTMLInputElement).click();
    flushSync();
    expect(b.sent()).toEqual([{ k: 'mode', mode: 'ask' }]);
    say(b, { link: connected, settings: { ...defaultSettings(), mode: 'ask' } });
    expect(words('works')).toContain('Galamay works only in the chats you choose in the side panel.');
    expect((one('mode-ask') as HTMLInputElement).checked).toBe(true);
    say(b, { link: connected, settings: { ...defaultSettings(), mode: 'off' } });
    expect(words('works')).toContain('Galamay is off.');
    expect(all('open-site')).toEqual([]);
    click('change-works');
    expect(one('mode-ask')).toBeNull();
  });

  it.each<[LinkStatus, boolean]>([
    [{ kind: 'app_not_found', retryInMs: 1, found: 'nothing' }, true],
    [{ kind: 'disconnected', retryInMs: 1, found: 'nothing' }, true],
    [{ kind: 'app_not_found', retryInMs: 1, found: 'nothing', unconfirmed: true }, false],
    [{ kind: 'app_not_found', retryInMs: 1, found: 'other_app' }, false],
    [{ kind: 'connecting' }, false],
    [{ kind: 'old_pairing' }, false],
  ])('asks for a code unless the browser is paired (%o)', async (link, done) => {
    const b = await open(Pair);
    say(b, { link });
    expect(one('works') !== null).toBe(done);
    expect(one('pair-code') === null).toBe(done);
  });
});

describe('a chat tab opened before Galamay was installed', () => {
  const site: BrowserOptions = { url: 'https://chat.example/c/1', matches: ['https://chat.example/*'] };

  it('is said to need a reload, with the button for it', async () => {
    const b = await open(Panel, site);
    say(b, { tabs: [] });
    await settle();
    expect(words('reload-needed')).toContain('Reload this page to use Galamay here.');
    expect(one('not-a-chat')).toBeNull();
    click('reload-page');
    expect(b.reload).toHaveBeenCalledExactlyOnceWith(1);
    // Once Galamay is on the page, the panel is about the chat again.
    say(b, { tabs: [tab()] });
    expect(one('reload-needed')).toBeNull();
    expect(one('footer')).not.toBeNull();
  });

  it('is judged again as the page loads or goes elsewhere', async () => {
    const b = await open(Panel, { ...site, status: 'loading' });
    say(b, { tabs: [] });
    expect(one('reload-needed')).toBeNull();
    await b.navigate('https://chat.example/c/1');
    expect(one('reload-needed')).not.toBeNull();
    await b.navigate('https://elsewhere.example/');
    expect(one('reload-needed')).toBeNull();
    // A change in another tab is not looked at.
    await b.navigate('https://chat.example/', 'complete', 2);
    expect(one('reload-needed')).toBeNull();
    await b.navigate(undefined);
    expect(one('not-a-chat')).not.toBeNull();
  });

  it('also where the panel was opened for that tab', async () => {
    history.replaceState(null, '', '/?tab=7');
    const b = await open(Panel, site);
    say(b, { tabs: [] });
    await settle();
    click('reload-page');
    expect(b.reload).toHaveBeenCalledExactlyOnceWith(7);
  });

  it('presses nothing once the tab is gone', async () => {
    const b = await open(Panel, site);
    say(b, { tabs: [] });
    await settle();
    const reload = one('reload-page') as HTMLButtonElement;
    const gone = b.front(null);
    await Promise.resolve();
    await Promise.resolve();
    reload.click();
    await gone;
    expect(b.reload).not.toHaveBeenCalled();
  });
});

describe('the panel away from a chat', () => {
  it('a panel for a tab the browser no longer has says it is no chat', async () => {
    history.replaceState(null, '', '/?tab=5');
    const b = panelBrowser();
    (chrome.tabs as unknown as { get: () => Promise<never> }).get = () => Promise.reject(new Error('No tab with id: 5'));
    shown = mount(Panel, { target: document.body });
    await settle();
    say(b, { tabs: [] });
    expect(one('not-a-chat')).not.toBeNull();
  });

  it('offers up to four sites and the rest behind All sites', () => {
    const onopen = vi.fn();
    show(NoChat, { sites: [{ id: 'x', name: 'No address' }], onopen });
    expect(all('open-site')).toEqual([]);
    expect(one('all-sites')).toBeNull();
    clear();
    show(NoChat, { sites: providers.slice(1, 3), onopen });
    expect(all('open-site')).toHaveLength(2);
    expect(one('all-sites')).toBeNull();
  });
});

describe('Stop on a program from the panel', () => {
  it.each([
    ['with a task', [task()]],
    ['without one', []],
  ])('is sent for the tab shown, %s', async (_when, tasks) => {
    const b = await open(Panel);
    say(b, { tabs: [tab({ processes: program })], tasks });
    click('process-stop');
    expect(b.sent()).toEqual([{ k: 'stop_process', tab: 1, process: 'p1' }]);
  });
});
