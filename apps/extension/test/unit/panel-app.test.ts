// @vitest-environment jsdom
/**
 * The whole side panel, used as a user uses it: what it shows in every state
 * of the link, the chat and the task, what each control sends to the
 * background and how often, and what happens when the background restarts,
 * the browser refuses a permission or another tab comes to the front.
 */
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../src/ui/sidepanel/App.svelte';
import { PANEL_PORT, defaultSettings, type Snapshot } from '../../src/shared/internal.ts';
import type { LinkStatus } from '../../src/background/link.ts';
import { setPathStyle } from '../../src/ui/lib/visible.ts';
import { ATTACH_LOST, PAGE_WORDS } from '../../src/ui/lib/attach-page.ts';
import { PROBE_PROBLEM_TEXT } from '../../src/ui/lib/text.ts';
import { all, button, click, one, page, send, key, words } from './component-fake.svelte.ts';
import { call, card, panelBrowser, settle, snapshot, tab, task, waiting, type BrowserOptions, type PanelBrowser } from './panel-world.ts';

let shown: ReturnType<typeof mount> | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  close();
  document.body.replaceChildren();
  history.replaceState(null, '', '/');
  setPathStyle('posix');
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function close(): void {
  if (shown) void unmount(shown);
  shown = null;
  flushSync();
}

/** The panel opened in the browser, before the background has answered. */
async function open(opts: BrowserOptions = {}, address = '/'): Promise<PanelBrowser> {
  const b = panelBrowser(opts);
  history.replaceState(null, '', address);
  shown = mount(App, { target: document.body });
  await settle();
  return b;
}

/** The panel with the background's first answer in it. */
async function panel(more: Partial<Snapshot> = {}, opts: BrowserOptions = {}): Promise<PanelBrowser> {
  const b = await open(opts);
  show(b, more);
  await settle();
  return b;
}

function show(b: PanelBrowser, more: Partial<Snapshot> = {}): void {
  b.say({ k: 'snapshot', snapshot: snapshot(more) });
}

const input = (id: string): HTMLInputElement => {
  const found = one(id);
  if (!(found instanceof HTMLInputElement)) throw new Error(`no input ${id}`);
  return found;
};

async function press(id: string, index = 0): Promise<void> {
  click(id, index);
  await settle();
}

/** Opens the settings view, where what is set once is. */
const settings = (): Promise<void> => press('open-settings');

describe('before the background has answered', () => {
  it('says it is loading, on the port of the panel, and already leads to pairing and help', async () => {
    const b = await open();
    expect(page()).toContain('Loading.');
    expect(b.ports).toHaveLength(1);
    expect(b.last().name).toBe(PANEL_PORT);
    expect(b.last().posted).toEqual([{ k: 'subscribe' }]);
    expect(one('switches')).toBeNull();
    await settings();
    expect(one('switches')).toBeNull();
    click('open-pairing');
    expect(b.openOptionsPage).toHaveBeenCalledTimes(1);
  });

  it('takes no message it does not know', async () => {
    const b = await open();
    b.last().say({ k: 'approve_everything' });
    b.last().say(null);
    flushSync();
    expect(page()).toContain('Loading.');
  });

  it('shows Help and About in place of everything else; Back returns to the settings, then to the panel', async () => {
    const b = await panel({ link: { kind: 'connecting' }, session: null });
    await settings();
    expect(one('settings')).not.toBeNull();
    expect(one('open-settings')?.getAttribute('aria-expanded')).toBe('true');
    // The focus is not lost with the button that opened the view.
    expect(document.activeElement).toBe(one('settings-back'));
    click('open-help');
    expect(one('info-help')).not.toBeNull();
    expect(one('link-status')).toBeNull();
    expect(document.activeElement).toBe(one('info-back'));
    await press('info-back');
    expect(one('info-help')).toBeNull();
    click('open-about');
    expect(words('about-version')).toBe('9.8.7');
    await press('info-back');
    await press('settings-back');
    expect(one('link-status')).not.toBeNull();
    expect(document.activeElement).toBe(one('open-settings'));
    expect(b.sent()).toEqual([]);
  });

  it('closes the settings with Escape, one view at a time, and with the button that opened them', async () => {
    await panel();
    await settings();
    click('open-help');
    send(one('info-back') as Element, key('keydown', 'Escape'));
    await settle();
    expect(one('settings')).not.toBeNull();
    send(one('settings') as Element, key('keydown', 'a'));
    await settle();
    send(one('settings') as Element, key('keydown', 'Escape'));
    await settle();
    expect(one('settings')).toBeNull();
    // With nothing open, Escape does nothing.
    send(one('sidepanel') as Element, key('keydown', 'Escape'));
    await settle();
    await settings();
    await settings();
    expect(one('settings')).toBeNull();
  });
});

describe('the link to the app, in every state', () => {
  const states: Array<[LinkStatus, string, 'pair' | 'retry' | 'none']> = [
    [{ kind: 'not_paired' }, 'Not paired with the Galamay app.', 'pair'],
    [{ kind: 'old_pairing' }, 'the old pairing no longer works', 'pair'],
    [{ kind: 'pairing' }, 'Pairing', 'none'],
    [{ kind: 'pairing_failed', reason: 'bad_code', message: 'The code has six digits.' }, 'Pairing failed:', 'pair'],
    [{ kind: 'connecting' }, 'Connecting to the Galamay app', 'none'],
    [{ kind: 'app_not_found', retryInMs: 3000, found: 'nothing' }, 'Open the Galamay app.', 'retry'],
    [{ kind: 'disconnected', retryInMs: 3000, found: 'needs_update' }, 'Galamay needs an update', 'retry'],
  ];

  it.each(states)('%o', async (link, said, offers) => {
    const b = await panel({ link, session: null });
    expect(one('link-status')?.dataset['kind']).toBe(link.kind);
    expect(one('sidepanel')?.dataset['link']).toBe(link.kind);
    expect(words('link-status-text')).toContain(said);
    // One thing to do, and no other Pairing control.
    expect(all('open-pairing')).toHaveLength(offers === 'pair' ? 1 : 0);
    // Unpaired, there is nothing else in the panel: the header, the line and the button.
    expect(one('footer') === null).toBe(offers === 'pair');
    if (offers === 'pair') {
      expect(words('open-pairing')).toBe('Pair with the app');
      expect(one('no-task')).toBeNull();
      await press('open-pairing');
      expect(b.openOptionsPage).toHaveBeenCalledTimes(1);
    }
    if (offers === 'retry') {
      await press('retry');
      expect(b.sent()).toEqual([{ k: 'reconnect' }]);
    } else {
      expect(one('retry')).toBeNull();
      expect(b.sent()).toEqual([]);
    }
    // Only when nothing answered at all may it be another browser.
    expect(one('still-not') !== null).toBe(link.kind === 'app_not_found');
  });

  it('says nothing of the link while the app is there', async () => {
    await panel();
    expect(one('link-status')).toBeNull();
    expect(one('sidepanel')?.dataset['link']).toBe('connected');
  });

  it('counts the messages that wait for the app, only while it is away', async () => {
    const b = await panel({ link: { kind: 'connecting' }, session: null, waiting: 1 });
    expect(words('waiting')).toBe('1 message waits for the app and goes out once it is connected.');
    show(b, { link: { kind: 'connecting' }, session: null, waiting: 3 });
    expect(words('waiting')).toBe('3 messages wait for the app and go out once it is connected.');
    show(b, { waiting: 3 });
    expect(one('waiting')).toBeNull();
  });

  it('shows the last error of the app and how many of its messages were not understood', async () => {
    const b = await panel({ lastError: 'The disk is full \u{202E}fdp', dropped: 1 });
    expect(words('last-error')).toContain('The app reported an error: The disk is full \\u{202E}fdp');
    expect(words('dropped')).toBe('Ignored 1 invalid message from the app.');
    show(b, { dropped: 2 });
    expect(words('dropped')).toBe('Ignored 2 invalid messages from the app.');
    expect(one('last-error')).toBeNull();
  });
});

describe('which tab the panel is about', () => {
  const two = [tab({ state: 'busy' }), tab({ tab: 2, providerName: 'Other chat', state: 'busy' })];

  it.each(['activated', 'focused'] as const)('follows the tab in front (%s)', async (how) => {
    const b = await panel({ tabs: two });
    expect(one('sidepanel')?.dataset['tab']).toBe('1');
    expect(words('chat-state')).toContain('Mock chat');
    await b.front(2, how);
    expect(one('sidepanel')?.dataset['tab']).toBe('2');
    expect(words('chat-state')).toContain('Other chat');
  });

  it('offers a new chat on a tab that is no chat page, and where no tab is found', async () => {
    const sites = ['a', 'b', 'c', 'd', 'e', 'f'].map((id) => ({ id, name: `Site ${id}`, url: `https://${id}.example/new` }));
    const b = await panel({ providers: [{ id: 'mock', name: 'Mock chat' }, ...sites] });
    await b.front(9);
    expect(words('not-a-chat')).toContain('Open a chat page to use Galamay here.');
    // Four at once; a site with no address for a new chat is not offered; the rest are behind "All sites".
    const buttons = all('open-site');
    expect(buttons.map((e) => e.dataset['site'])).toEqual(['a', 'b', 'c', 'd', 'e', 'f']);
    expect(buttons.filter((e) => e.closest('details') === null)).toHaveLength(4);
    expect(words('all-sites')).toContain('All sites');
    await press('open-site', 4);
    expect(b.create).toHaveBeenCalledWith({ url: 'https://e.example/new' });
    expect(one('chat-state')).toBeNull();
    expect(one('attach-page')).toBeNull();
    await b.front(null);
    expect(one('sidepanel')?.dataset['tab']).toBe('');
    expect(one('not-a-chat')).not.toBeNull();
  });

  it('stays with the tab it was opened for, whichever tab is in front', async () => {
    const b = await open({ tab: 1 }, '/sidepanel.html?tab=2');
    show(b, { tabs: two });
    expect(one('sidepanel')?.dataset['tab']).toBe('2');
    await b.front(1);
    await b.front(1, 'focused');
    expect(one('sidepanel')?.dataset['tab']).toBe('2');
    expect(b.activated.set.size + b.focused.set.size).toBe(0);
  });

  it.each(['?tab=two', '?tab=-2', '?tab=12345678901', '?tab=2x'])('follows the front tab where the address names none (%s)', async (query) => {
    const b = await open({ tab: 1 }, `/sidepanel.html${query}`);
    show(b, { tabs: two });
    expect(one('sidepanel')?.dataset['tab']).toBe('1');
  });

  it('stops listening and stays disconnected once it is closed', async () => {
    const b = await panel();
    close();
    expect(b.last().closed).toBe(true);
    expect(b.activated.set.size + b.focused.set.size).toBe(0);
    b.last().drop();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(b.ports).toHaveLength(1);
  });

  it('a panel for one tab closes its connection too', async () => {
    const b = await open({}, '/?tab=1');
    close();
    expect(b.last().closed).toBe(true);
  });
});

describe('what is shown of the chat', () => {
  it('a build for no site says so', async () => {
    await panel({ providers: [], tabs: [] });
    expect(words('no-providers')).toContain('This build of Galamay supports no chat site.');
    expect(one('no-task')).toBeNull();
  });

  it('names the site and its state while the chat is not ready, and the model in the settings', async () => {
    const b = await panel({ tabs: [tab({ model: 'Large' })] });
    expect(one('chat-state')).toBeNull();
    expect(one('sidepanel')?.dataset['chat']).toBe('ready');
    await settings();
    expect(words('chat-model')).toBe('Mock chat. Model: Large');
    show(b, { tabs: [tab({ state: 'busy' })] });
    expect(one('chat-model')).toBeNull();
    await press('settings-back');
    expect(words('chat-state')).toBe('Mock chat The AI is answering');
    expect(one('chat-state')?.dataset['state']).toBe('busy');
  });

  it('a page that is closed or reloading has no notes, no problems and no button to use it', async () => {
    await panel({ tabs: [tab({ live: false, inUse: false, problems: ['composer'], notes: ['background'], probeFailed: true })] });
    expect(words('chat-state')).toBe('Mock chat Page closed or reloading');
    expect(one('page-problem')).toBeNull();
    expect(one('page-note-background')).toBeNull();
    expect(one('probe-problem')).toBeNull();
    expect(one('use-chat')).toBeNull();
    expect(one('attach-page')).toBeNull();
  });

  it('says what is wrong with the page, offers to check again, once per press', async () => {
    const b = await panel({ tabs: [tab({ problems: ['composer'], probeFailed: true, notes: ['web_search', 'site_asks'] })] });
    expect(words('page-problem')).toContain('cannot find the message box');
    expect(words('probe-problem')).toContain(PROBE_PROBLEM_TEXT);
    expect(words('page-note-web_search')).toContain("Mock chat's web search is on");
    expect(words('page-note-site_asks')).toContain('Mock chat is asking to allow something.');
    await press('probe-again');
    expect(b.sent()).toEqual([{ k: 'probe', tab: 1 }]);
  });

  it('a page of the site that is no chat says only that', async () => {
    await panel({ tabs: [tab({ problems: ['off_route'], probeFailed: true, inUse: false })] });
    expect(words('page-problem')).toBe('Not a chat page of this site. Open a chat to use Galamay here.');
    expect(one('probe-problem')).toBeNull();
    expect(one('use-chat')).toBeNull();
    expect(one('attach-page')).toBeNull();
  });

  it('keeps the warning of a waiting file until the user says it is gone', async () => {
    const b = await panel({ tabs: [tab({ pageFile: true })] });
    await press('page-file-gone');
    expect(b.sent()).toEqual([{ k: 'file_gone', tab: 1 }]);
    // Only the background takes the warning away.
    expect(one('page-file')).not.toBeNull();
    show(b);
    expect(one('page-file')).toBeNull();
  });

  it('says what the attachment settings of the app mean on this site, in the settings', async () => {
    await panel({ appSettings: { longResultsAsFile: true, aiAttachments: true }, providers: [{ id: 'mock', name: 'Mock chat', attach: 'verified' }] });
    expect(one('files-note')).toBeNull();
    await settings();
    expect(words('files-note')).toContain('attached to Galamay');
  });

  it('shows what the chat may do and the commands it started', async () => {
    await panel({
      tabs: [tab({ limits: { access: 'read_only', plan: false, off: ['commands', 'git'] }, processes: { at: Date.now(), list: [{ id: 'p1', command: 'npm run dev', running: true, state: 'running', started_at: 0, running_ms: 5000 }] } })],
    });
    expect(words('chat-limits-name')).toBe('Read only');
    expect(words('chat-limits-off')).toBe('Tools off in this chat: Commands, Git.');
    expect(words('process-time')).toBe('5 s');
    await vi.advanceTimersByTimeAsync(2000);
    flushSync();
    expect(words('process-time')).toBe('7 s');
  });

  it('puts a saved prompt into the message box of the tab shown, once per press, and says there when it could not', async () => {
    const b = await panel({ prompts: [{ name: 'tidy', line: 'Tidy the folder' }, { name: 'sum', line: 'Sum it up' }] });
    // In the view where its notices are, not behind the settings button.
    await press('prompt-insert', 1);
    show(b, { prompts: [{ name: 'sum', line: 'Sum it up' }], notices: [{ id: 1, at: 0, tab: 1, kind: 'not_sent', text: 'The prompt could not be put into the message box.' }] });
    expect(words('tab-notice')).toContain('could not be put into the message box');
    expect(one('prompts')).not.toBeNull();
    expect(b.sent()).toEqual([{ k: 'insert', tab: 1, name: 'sum' }]);
    show(b, { prompts: [] });
    expect(one('prompts')).toBeNull();
  });

  it('says when the tab has no task', async () => {
    await panel();
    expect(words('no-task')).toContain('No task in this tab yet.');
    expect(one('task')).toBeNull();
  });
});

describe('the approval mode of the app', () => {
  it('is one word in the footer, with one button to be asked first and where to turn it back on', async () => {
    const b = await panel({ approvalMode: 'bypass' });
    expect(words('approval-mode-name')).toBe('Bypass');
    expect(one('mode-raise-note')).toBeNull();
    await press('mode-lower-manual');
    expect(b.sent()).toEqual([{ k: 'set_mode', mode: 'manual' }]);
    show(b, { approvalMode: 'manual' });
    expect(words('approval-mode-name')).toBe('Manual');
    expect(one('mode-lower-manual')).toBeNull();
    expect(words('mode-raise-note')).toBe('Turn it back on in the Galamay app.');
  });

  it.each([
    ['no session is confirmed', { session: null }],
    ['an answer is pending', { modePending: true }],
  ])('cannot be changed while %s', async (_why, more) => {
    const b = await panel({ approvalMode: 'auto', ...more });
    expect(button('mode-lower-manual').disabled).toBe(true);
    await press('mode-lower-manual');
    expect(b.sent()).toEqual([]);
  });

  it('is not shown before the app has named it, and says why a change was not made', async () => {
    const b = await panel({ approvalMode: null });
    expect(one('approval-mode')).toBeNull();
    show(b, { approvalMode: 'auto', modePending: true });
    expect(words('mode-pending')).toContain('Asking the Galamay app');
    show(b, { approvalMode: 'auto', modeNote: 'The app did not take it.' });
    expect(words('mode-note')).toBe('The app did not take it.');
  });
});

describe('how Galamay works', () => {
  it('each way of working is sent as chosen', async () => {
    const b = await panel();
    await settings();
    for (const mode of ['ask', 'off'] as const) {
      input(`mode-${mode}`).click();
      flushSync();
    }
    expect(b.sent()).toEqual([
      { k: 'mode', mode: 'ask' },
      { k: 'mode', mode: 'off' },
    ]);
  });

  it('uses Galamay in the chat shown, or stops, once per press', async () => {
    const b = await panel({ tabs: [tab({ inUse: false })], settings: { ...defaultSettings(), mode: 'ask' } });
    await press('use-chat');
    expect(b.sent()).toEqual([{ k: 'use', tab: 1, on: true }]);
    show(b, { settings: { ...defaultSettings(), mode: 'ask' } });
    expect(one('use-chat')).toBeNull();
    await settings();
    await press('stop-chat');
    expect(b.sent().at(-1)).toEqual({ k: 'use', tab: 1, on: false });
    expect(b.sent()).toHaveLength(2);
  });

  it('says where Galamay works in the footer, which opens the settings', async () => {
    const b = await panel();
    expect(words('works-in')).toBe('Works in every chat');
    show(b, { settings: { ...defaultSettings(), mode: 'ask' } });
    expect(words('works-in')).toBe('Only when I ask');
    show(b, { settings: { ...defaultSettings(), mode: 'off' } });
    expect(words('works-in')).toBe('Galamay is off');
    show(b, { settings: { ...defaultSettings(), offSites: ['mock'] } });
    expect(words('works-in')).toBe('Off on Mock chat');
    await press('works-in');
    expect(one('switches')).not.toBeNull();
  });

  it('switches the site, the collapsing and the Skip press, and sets the pace', async () => {
    const b = await panel();
    await settings();
    input('switch-site').click();
    input('switch-collapse').click();
    input('switch-skip-card').click();
    const pace = input('pacing');
    pace.value = '5';
    send(pace, new Event('change', { bubbles: true }));
    await press('instructions-again');
    expect(b.sent()).toEqual([
      { k: 'switch', on: false, provider: 'mock' },
      { k: 'collapse', on: false },
      { k: 'skip_card', on: false },
      { k: 'pacing', provider: 'mock', ms: 5000 },
      { k: 'again', tab: 1 },
    ]);
    expect(words('instructions-again-note')).toContain('once more');
  });

  it('a note about the instructions of one tab is not shown for another', async () => {
    const two = { tabs: [tab(), tab({ tab: 2 })] };
    const b = await panel(two);
    await settings();
    await press('instructions-again');
    await b.front(2);
    expect(one('instructions-again-note')).toBeNull();
  });
});

describe('a task', () => {
  it('that runs is stopped by one press, one message', async () => {
    const b = await panel({ tasks: [task()] });
    await press('stop');
    expect(b.sent()).toEqual([{ k: 'stop', task: 't1' }]);
  });

  it('stops one call of a server by the id of the call', async () => {
    const b = await panel({ tasks: [task({ cards: [card({ tool: 'mcp.a.b', status: 'running', call_id: 'k7', id: 't1:1:k7' })] })] });
    await press('stop-call');
    expect(b.sent()).toEqual([{ k: 'stop_call', task: 't1', callId: 'k7' }]);
  });

  it('shows only the newest of the tab, five before it, and none of another tab', async () => {
    const tasks = [1, 2, 3, 4, 5, 6, 7].map((n) => task({ task: `t${String(n)}`, state: 'done', updatedAt: n, startedAt: n }));
    await panel({ tasks: [...tasks, task({ task: 'other', tab: 2, startedAt: 99 })] });
    expect(one('task')?.dataset['taskId']).toBe('t7');
    expect(all('earlier-task').map((e) => e.dataset['taskId'])).toEqual(['t6', 't5', 't4', 't3', 't2']);
  });

  it('is undone only after the question was answered yes, once', async () => {
    const b = await panel({ tasks: [task({ state: 'done', cards: [card()] })] });
    await press('undo');
    expect(b.sent()).toEqual([]);
    await press('undo-confirm-yes');
    expect(b.sent()).toEqual([{ k: 'undo', task: 't1' }]);
    expect(one('undo-confirm')).toBeNull();
  });

  it('the question takes the focus on keeping the changes, and Escape keeps them', async () => {
    const b = await panel({ tasks: [task({ state: 'done', cards: [card()] })] });
    await press('undo');
    expect(document.activeElement?.textContent.trim()).toBe('Keep the changes');
    send(document.activeElement as Element, key('keydown', 'Escape'));
    await settle();
    expect(one('undo-confirm')).toBeNull();
    expect(document.activeElement).toBe(one('undo'));
    expect(b.sent()).toEqual([]);
  });

  it('an earlier one is undone by its own id', async () => {
    const b = await panel({
      tasks: [task({ task: 'now', startedAt: 2 }), task({ task: 'before', state: 'done', startedAt: 1, undoable: 2 })],
    });
    await press('earlier-undo');
    await press('earlier-undo-confirm-yes');
    expect(b.sent()).toEqual([{ k: 'undo', task: 'before' }]);
  });

  it('a question asked about one task never undoes the task of another tab', async () => {
    const done = (id: string, on: number) => task({ task: id, tab: on, state: 'done', cards: [card({ id: `${id}:1:a` })] });
    const b = await panel({ tabs: [tab(), tab({ tab: 2 })], tasks: [done('first', 1), done('second', 2)] });
    await press('undo');
    await b.front(2);
    expect(one('task')?.dataset['taskId']).toBe('second');
    one('undo-confirm-yes')?.click();
    await settle();
    expect(b.sent()).toEqual([]);
  });

  it('writes the paths the way the system of the app does, also after that changes', async () => {
    const tasks = [task({ state: 'done', cards: [card({ summary: 'Write c/d.txt', paths: ['c/d.txt'] })] })];
    const b = await panel({ tasks, pathStyle: 'windows' });
    expect(words('card-summary')).toBe('Write c\\d.txt');
    show(b, { tasks, pathStyle: 'posix' });
    expect(words('card-summary')).toBe('Write c/d.txt');
  });
});

describe('what Galamay is doing for the chat', () => {
  it('sends the typed message now, or goes on with the paused task, once per press', async () => {
    const paused = tab({ activity: { kind: 'paused', sendNow: true, canContinue: true } });
    const b = await panel({ tabs: [paused], tasks: [task({ state: 'paused' })] });
    await press('send-now');
    await press('continue');
    expect(b.sent()).toEqual([
      { k: 'send_now', tab: 1 },
      { k: 'continue', task: 't1' },
    ]);
  });

  it('offers nothing to go on with where the panel holds no task', async () => {
    await panel({ tabs: [tab({ activity: { kind: 'paused', canContinue: true } })] });
    expect(one('continue')).toBeNull();
    expect(one('no-task')).not.toBeNull();
  });
});

describe('what was not done, and notices', () => {
  const stopped = [task({ state: 'done', cards: [card()] })];

  it('says why, as a failure, and keeps it while nothing about the task changed', async () => {
    const b = await panel({ tasks: stopped });
    b.say({ k: 'refused', what: 'undo', why: 'The Galamay app is not connected.' });
    expect(words('notice')).toContain('Not done. The Galamay app is not connected.');
    expect(one('notice')?.dataset['kind']).toBe('not_done');
    show(b, { tasks: stopped, dropped: 1 });
    expect(one('notice')).not.toBeNull();
  });

  it('says a late answer as a plain note', async () => {
    const b = await panel();
    b.say({ k: 'refused', what: 'decision', why: 'This request is already answered.', note: true });
    expect(one('notice')?.dataset['kind']).toBe('note');
    expect(words('notice')).toBe('This request is already answered.');
  });

  it.each([
    ['its state changed', [task({ state: 'stopped', cards: [card()] })]],
    ['the app no longer has it', [task({ state: 'done', gone: true, cards: [card()] })]],
    ['another task took its place', [task({ task: 't2', state: 'done', startedAt: 5 })]],
    ['it offers other calls', [waiting([call('z')])]],
  ])('takes it away once %s', async (_why, tasks) => {
    const b = await panel({ tasks: stopped });
    b.say({ k: 'refused', what: 'stop', why: 'Too late.' });
    show(b, { tasks });
    expect(one('notice')).toBeNull();
  });

  it('keeps an answer that came before the state, and shows it with the state', async () => {
    const b = await open();
    b.say({ k: 'refused', what: 'decision', why: 'This request is already answered.', note: true });
    show(b);
    expect(words('notice')).toBe('This request is already answered.');
  });

  it('takes no answer meant for the pairing page', async () => {
    const b = await panel({ tasks: stopped });
    const before = page();
    b.say({ k: 'pair_result', req: 1, result: { ok: true } });
    expect(page()).toBe(before);
  });

  it('does not show a refusal about one tab on another', async () => {
    const b = await panel({ tabs: [tab(), tab({ tab: 2 })], tasks: stopped });
    b.say({ k: 'refused', what: 'undo', why: 'The Galamay app is not connected.' });
    await b.front(2);
    expect(one('notice')).toBeNull();
  });

  it('takes it away when the user asks for the next thing', async () => {
    const b = await panel({ tasks: stopped });
    b.say({ k: 'refused', what: 'undo', why: 'Try again in a moment.' });
    await press('undo');
    await press('undo-confirm-yes');
    expect(one('notice')).toBeNull();
    expect(b.sent()).toEqual([{ k: 'undo', task: 't1' }]);
  });

  it('no longer says what was not done for one tab once another is in front', async () => {
    const b = await panel({ tabs: [tab(), tab({ tab: 2 })] });
    b.say({ k: 'refused', what: 'undo', why: 'The Galamay app is not connected.' });
    expect(one('notice')).not.toBeNull();
    await b.front(1);
    expect(one('notice')).not.toBeNull();
    await b.front(2);
    expect(one('notice')).toBeNull();
  });

  it('shows the notices of this tab and of every tab, newest first, each to dismiss', async () => {
    const note = (id: number, on: number | null, text: string) => ({ id, at: id, tab: on, kind: 'oversize' as const, text });
    const b = await panel({ notices: [note(1, 1, 'first'), note(2, 2, 'elsewhere'), note(3, null, 'for all')] });
    expect(all('tab-notice').map((n) => n.textContent.includes('for all'))).toEqual([true, false]);
    expect(page()).not.toContain('elsewhere');
    await press('dismiss-notice', 1);
    expect(b.sent()).toEqual([{ k: 'dismiss', id: 1 }]);
  });
});

describe('when the background restarts', () => {
  it('keeps what was shown, connects again and asks for the state', async () => {
    const b = await panel({ tasks: [task()] });
    b.last().drop();
    await vi.advanceTimersByTimeAsync(100);
    flushSync();
    expect(b.ports).toHaveLength(2);
    expect(b.last().posted).toEqual([{ k: 'subscribe' }]);
    expect(one('task')).not.toBeNull();
    show(b, { tasks: [task({ state: 'done' })] });
    expect(words('task-state')).toBe('Done');
  });

  it('delivers a press made while it was away to the new one, once', async () => {
    const b = await panel({ tasks: [task()] });
    b.last().drop();
    await press('stop');
    expect(b.sent()).toEqual([]);
    await vi.advanceTimersByTimeAsync(100);
    expect(b.ports[1]?.posted).toEqual([{ k: 'subscribe' }, { k: 'stop', task: 't1' }]);
  });
});

describe('"Attach a page" from the panel', () => {
  const pages = [{ id: 5, url: 'https://one.example.org/a', title: 'One' }];
  const chat = { tabs: [tab()] };

  async function chosen(more: Partial<Snapshot> = chat): Promise<PanelBrowser> {
    const b = await panel(more, { tabs: pages });
    await press('attach-page');
    input('attach-tab').click();
    flushSync();
    return b;
  }

  const asked = (b: PanelBrowser) => b.sent().filter((m) => m.k === 'attach_page');

  it('hands the chosen page to the chat of this tab once, and says what came of it', async () => {
    const b = await chosen();
    await press('attach-chosen');
    expect(asked(b)).toMatchObject([{ k: 'attach_page', req: 1, tab: 1, name: 'page-one.example.org.txt' }]);
    expect(asked(b)[0]).toMatchObject({ text: expect.stringContaining('text of 5') as unknown });
    // An answer to something else is not taken for it.
    b.say({ k: 'attach_result', req: 9, error: null });
    await settle();
    expect(one('attach-said')).toBeNull();
    b.say({ k: 'attach_result', req: 1, error: null });
    await settle();
    expect(words('attach-said')).toBe('Attached page-one.example.org.txt. It goes to Mock chat when you send your message.');
    expect(b.granted.size).toBe(0);
  });

  it('says why the chat did not take it', async () => {
    const b = await chosen();
    await press('attach-chosen');
    b.say({ k: 'attach_result', req: 1, error: 'The message box is in use.' });
    await settle();
    expect(words('attach-said')).toBe('The message box is in use.');
  });

  it('a restart of the background while the chat page is asked says to look at the message box', async () => {
    const b = await chosen();
    await press('attach-chosen');
    b.last().drop();
    await settle();
    expect(words('attach-said')).toBe(ATTACH_LOST);
  });

  it('tells a new background which permissions are still out for an open list', async () => {
    const b = await chosen();
    const claim = b.sent().find((m) => m.k === 'page_access');
    expect(claim).toMatchObject({ open: true });
    b.last().drop();
    await vi.advanceTimersByTimeAsync(100);
    expect(b.last().posted).toEqual([{ k: 'subscribe' }, claim]);
    // Once given back, it is not named again.
    await press('attach-cancel');
    b.last().drop();
    await vi.advanceTimersByTimeAsync(1000);
    expect(b.ports).toHaveLength(3);
    expect(b.last().posted).toEqual([{ k: 'subscribe' }]);
  });

  it('sends nothing when the browser refuses, and says so', async () => {
    const b = await panel(chat, { tabs: pages, allow: false });
    await press('attach-page');
    expect(words('attach-said')).toBe(PAGE_WORDS.refusedTabs);
    expect(asked(b)).toEqual([]);
    expect(one('attach-tab')).toBeNull();
    expect(b.granted.size).toBe(0);
  });

  it('closes the list and gives the permissions back when another tab comes to the front', async () => {
    const two = { tabs: [tab(), tab({ tab: 2 })] };
    const b = await chosen(two);
    expect(b.granted.size).toBeGreaterThan(0);
    await b.front(2);
    await settle();
    expect(one('attach-tab')).toBeNull();
    expect(b.granted.size).toBe(0);
    expect(b.sent().at(-1)).toMatchObject({ k: 'page_access', open: false });
  });

  it('is offered for a site that takes no files, and says so without asking for anything', async () => {
    const b = await panel({ providers: [{ id: 'mock', name: 'Mock chat', attach: 'none' }] });
    await press('attach-page');
    expect(words('attach-said')).toContain('Mock chat has no way to attach a file');
    expect(b.request).not.toHaveBeenCalled();
  });
});

describe('chat sites the browser has not allowed (Firefox)', () => {
  const hosts = ['https://chat.example/*'];

  it('asks from the click, says when it was refused, and says to reload once allowed', async () => {
    const b = await open({ hosts, allow: false });
    expect(words('site-access-sites')).toContain('chat.example');
    click('site-access-allow');
    // Asked in the click itself: the browser takes the question only from there.
    expect(b.request).toHaveBeenCalledTimes(1);
    expect(b.request).toHaveBeenCalledWith({ origins: hosts });
    await settle();
    expect(one('site-access-refused')).not.toBeNull();
    b.answerPermission(true);
    await press('site-access-allow');
    expect(one('site-access')).toBeNull();
    expect(words('site-access-granted')).toContain('Reload the chat page');
  });

  it('notices a site allowed in the settings of the browser', async () => {
    const b = await open({ hosts });
    b.granted.add(hosts[0] as string);
    (globalThis as unknown as { chrome: { permissions: { onAdded: { fire(): void } } } }).chrome.permissions.onAdded.fire();
    await settle();
    expect(one('site-access')).toBeNull();
    expect(one('site-access-granted')).toBeNull();
  });
});
