// @vitest-environment jsdom
/**
 * The parts of the side panel, each in the states the whole page does not
 * easily reach: what is said in them, what their buttons do, and what they
 * leave behind when they go.
 */
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Alert from '../../src/ui/components/Alert.svelte';
import ModeLine from '../../src/ui/components/ModeLine.svelte';
import ApprovalView from '../../src/ui/components/ApprovalView.svelte';
import AttachPage from '../../src/ui/components/AttachPage.svelte';
import CardItem from '../../src/ui/components/CardItem.svelte';
import ChatLimitsLine from '../../src/ui/components/ChatLimitsLine.svelte';
import CommandView from '../../src/ui/components/CommandView.svelte';
import Confirm from '../../src/ui/components/Confirm.svelte';
import CopyButton from '../../src/ui/components/CopyButton.svelte';
import EarlierTasks from '../../src/ui/components/EarlierTasks.svelte';
import ExternalView from '../../src/ui/components/ExternalView.svelte';
import FileContent from '../../src/ui/components/FileContent.svelte';
import FolderContents from '../../src/ui/components/FolderContents.svelte';
import Glyph from '../../src/ui/components/Glyph.svelte';
import InfoView from '../../src/ui/components/InfoView.svelte';
import { FROM_APP } from '../../src/shared/internal.ts';
import LinkStatusLine from '../../src/ui/components/LinkStatusLine.svelte';
import PathText from '../../src/ui/components/PathText.svelte';
import ProcessesStrip from '../../src/ui/components/ProcessesStrip.svelte';
import PromptList from '../../src/ui/components/PromptList.svelte';
import SafeText from '../../src/ui/components/SafeText.svelte';
import Switches from '../../src/ui/components/Switches.svelte';
import UseHere from '../../src/ui/components/UseHere.svelte';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';
import UndoTask from '../../src/ui/components/UndoTask.svelte';
import type { Activity } from '../../src/shared/activity.ts';
import { connectBackground } from '../../src/ui/lib/background.ts';
import { setLanguage } from '../../src/generated/i18n/tr.ts';
import { setPathStyle, proseParts, piecesText } from '../../src/ui/lib/visible.ts';
import { defaultSettings, type ApprovalView as Request, type Settings, type TaskView } from '../../src/shared/internal.ts';
import { PAGES_MAX } from '../../src/shared/attach-page.ts';
import { PAGE_WORDS, type PageApi } from '../../src/ui/lib/attach-page.ts';
import type { CommandPreview, FileContent as Content } from '../../src/shared/protocol.ts';
import { all, button, clear, click, key, one, page, send, show, words } from './component-fake.svelte.ts';
import { fakeBrowser, type FakeOptions } from './page-fake.ts';
import { call, card, panelBrowser, settle, task, waiting } from './panel-world.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  clear();
  setPathStyle('posix');
  setLanguage('en', {});
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const noop = (): void => undefined;

/** A clipboard that keeps what was put on it, or refuses. */
function clipboard(works = true) {
  const writeText = vi.fn<(text: string) => Promise<void>>(() => (works ? Promise.resolve() : Promise.reject(new Error('no'))));
  vi.stubGlobal('navigator', { clipboard: { writeText }, languages: ['en'] });
  return writeText;
}

const boxes = (): HTMLInputElement[] => all('attach-tab') as HTMLInputElement[];
const tick = (i: number): void => {
  boxes()[i]?.click();
  flushSync();
};

describe('what Galamay is doing', () => {
  const head = (activity: Activity, more: Record<string, unknown> = {}) =>
    show(TaskPanel, { task: task({ state: activity.kind === 'paused' ? 'paused' : 'running' }), connected: true, session: 'S', decide: noop, stop: noop, undo: noop, activity, ...more });

  it('counts the seconds of a running call while it runs, and stops counting with it', async () => {
    vi.setSystemTime(100_000);
    const live = head({ kind: 'running', call: 'npm test', since: 100_000 });
    const before = words('activity-text');
    await vi.advanceTimersByTimeAsync(3000);
    flushSync();
    expect(words('activity-text')).not.toBe(before);
    expect(words('activity-text')).toContain('3 s');
    live['activity'] = { kind: 'typing' };
    flushSync();
    expect(vi.getTimerCount()).toBe(0);
    expect(words('activity-text')).toBe('Typing the results');
    expect(document.querySelector('.spinner')).not.toBeNull();
  });

  it.each<[Activity, string[]]>([
    [{ kind: 'paused' }, []],
    [{ kind: 'paused', sendNow: true }, ['send-now']],
    [{ kind: 'paused', canContinue: true }, ['continue']],
    [{ kind: 'held', sendNow: true, canContinue: true }, []],
  ])('offers only what a paused task allows (%o)', (activity, offered) => {
    const sendNow = vi.fn();
    const resume = vi.fn();
    head(activity, { sendNow, resume });
    for (const id of ['send-now', 'continue']) if (one(id)) click(id);
    expect([...(sendNow.mock.calls.length ? ['send-now'] : []), ...(resume.mock.calls.length ? ['continue'] : [])]).toEqual(offered);
    expect(document.querySelector('.spinner') === null).toBe(activity.kind === 'paused');
  });
});

describe('copying', () => {
  it('puts the whole message on the clipboard as it is shown, and says so for a moment', async () => {
    const writeText = clipboard();
    show(Alert, { kind: 'not_done', text: 'No \u{202E}txt', testid: 'why' });
    click('why-copy');
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(writeText).toHaveBeenCalledExactlyOnceWith('Not done. No \\u{202E}txt');
    expect(words('why-copy-said')).toBe('Copied');
    await vi.advanceTimersByTimeAsync(2000);
    flushSync();
    expect(words('why-copy-said')).toBe('');
  });

  it('says when the browser refused, for longer', async () => {
    clipboard(false);
    show(CopyButton, { text: 'x', what: 'Copy it', testid: 'c' });
    click('c');
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(words('c-said')).toBe('Not copied');
    await vi.advanceTimersByTimeAsync(2000);
    flushSync();
    expect(words('c-said')).toBe('Not copied');
    await vi.advanceTimersByTimeAsync(2000);
    flushSync();
    expect(words('c-said')).toBe('');
  });

  it('a path is copied as it is shown: the system’s separators, hidden characters as codes', async () => {
    const writeText = clipboard();
    setPathStyle('windows');
    show(PathText, { value: 'a/b\u{202E}c', copy: 'Copy the path' });
    document.querySelector<HTMLButtonElement>('button[aria-label="Copy the path"]')?.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(writeText).toHaveBeenCalledExactlyOnceWith('a\\b\\u{202E}c');
  });

  it('works without a test name, and leaves no timer behind when it goes', async () => {
    const writeText = clipboard();
    show(CopyButton, { text: 'x', what: 'Copy it' });
    document.querySelector<HTMLButtonElement>('button[aria-label="Copy it"]')?.click();
    await vi.advanceTimersByTimeAsync(0);
    expect(writeText).toHaveBeenCalledTimes(1);
    clear();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('only an urgent notice can be copied', () => {
    clipboard();
    show(Alert, { kind: 'note', text: 'Just so.' });
    expect(document.querySelector('button')).toBeNull();
    clear();
    show(Alert, { kind: 'app_error', text: 'Broken.' });
    expect(document.querySelectorAll('button')).toHaveLength(1);
  });
});

describe('the approval mode', () => {
  it('is not shown until the app named it', () => {
    show(ModeLine, { mode: null, pending: false, note: null, canChange: true, onlower: noop });
    expect(one('approval-mode')).toBeNull();
    expect(document.querySelector('button')).toBeNull();
  });

  it('has one button down to Manual and none up; after it says where to turn it back on', () => {
    const onlower = vi.fn();
    const live = show(ModeLine, { mode: 'bypass', pending: false, note: null, canChange: true, onlower });
    expect(one('mode-raise-note')).toBeNull();
    click('mode-lower-manual');
    expect(onlower).toHaveBeenCalledExactlyOnceWith('manual');
    live['mode'] = 'manual';
    live['pending'] = true;
    live['note'] = 'The app did not take it.';
    flushSync();
    expect(document.querySelector('button')).toBeNull();
    expect(words('mode-raise-note')).toBe('Turn it back on in the Galamay app.');
    expect(words('mode-pending')).toBe('Asking the Galamay app to change the mode.');
    expect(words('mode-note')).toBe('The app did not take it.');
    // Turned back on in the app: nothing to say about it.
    live['mode'] = 'auto';
    flushSync();
    expect(one('mode-raise-note')).toBeNull();
  });

  it('says nothing of turning back on where Manual was not chosen here', () => {
    show(ModeLine, { mode: 'manual', pending: false, note: null, canChange: true, onlower: noop });
    expect(one('mode-raise-note')).toBeNull();
  });
});

describe('"Attach a page"', () => {
  function attach(opts: FakeOptions & { noWay?: boolean; api?: Partial<PageApi> } = {}) {
    const browser = fakeBrowser(opts);
    const sendFile = vi.fn<(name: string, text: string) => Promise<string | null>>(() => Promise.resolve(null));
    const live = show(AttachPage, { site: 'Mock chat', noWay: opts.noWay ?? false, send: sendFile, claim: noop, api: { ...browser.api, ...opts.api } });
    return { browser, sendFile, live };
  }

  async function opened(opts: FakeOptions & { api?: Partial<PageApi> } = {}) {
    const made = attach(opts);
    await settle();
    click('attach-page');
    await settle();
    return made;
  }

  it('cannot be pressed before it is known what the user allowed themself', async () => {
    const browser = fakeBrowser();
    const { sendFile } = attach({ api: { access: { ...browser.access, granted: () => Promise.reject(new Error('no')) } } });
    await settle();
    expect(button('attach-page').disabled).toBe(true);
    click('attach-page');
    expect(sendFile).not.toHaveBeenCalled();
  });

  it('says when no other page is open, with nothing to attach', async () => {
    const { browser } = await opened({ tabs: [] });
    expect(words('attach-none')).toContain('No other web page is open');
    expect(one('attach-chosen')).toBeNull();
    click('attach-cancel');
    await settle();
    expect(browser.extra()).toEqual([]);
  });

  it(`takes at most ${String(PAGES_MAX)} pages, and a tick can be taken back`, async () => {
    const many = Array.from({ length: PAGES_MAX + 1 }, (_, i) => ({ id: i + 1, url: `https://p${String(i)}.example.org/`, title: `P${String(i)}` }));
    await opened({ tabs: many });
    for (let i = 0; i < PAGES_MAX; i++) tick(i);
    expect(boxes()[PAGES_MAX]?.disabled).toBe(true);
    tick(0);
    expect(boxes()[PAGES_MAX]?.disabled).toBe(false);
    expect(boxes().filter((b) => b.checked)).toHaveLength(PAGES_MAX - 1);
  });

  it('says why nothing was attached when the chosen sites are refused', async () => {
    const { browser, sendFile } = await opened({ answer: (p) => p.origins === undefined });
    tick(0);
    click('attach-chosen');
    await settle();
    expect(words('attach-said')).toBe(PAGE_WORDS.refusedSites);
    expect(sendFile).not.toHaveBeenCalled();
    expect(browser.extra()).toEqual([]);
  });

  it('says that a long page was cut', async () => {
    await opened({ read: () => Promise.resolve({ title: 't', url: 'https://one.example.org/a', text: 'start', cut: true }) });
    tick(0);
    click('attach-chosen');
    await settle();
    expect(words('attach-said')).toContain('A long page was cut.');
  });

  it('closes its list and gives the permissions back when the panel page is left', async () => {
    const { browser } = await opened();
    window.dispatchEvent(new Event('pagehide'));
    await settle();
    expect(one('attach-chosen')).toBeNull();
    expect(browser.extra()).toEqual([]);
  });

  it('keeps reading when the panel page is hidden meanwhile, and gives everything back after', async () => {
    let finish!: (v: unknown) => void;
    const { browser, sendFile } = await opened({ read: () => new Promise((done) => (finish = done)) });
    tick(0);
    click('attach-chosen');
    await settle();
    window.dispatchEvent(new Event('pagehide'));
    flushSync();
    expect(words('attach-tab')).toBe('');
    expect(one('attach-chosen')).not.toBeNull();
    finish({ title: 't', url: 'https://one.example.org/a', text: 'all', cut: false });
    await settle();
    expect(sendFile).toHaveBeenCalledTimes(1);
    expect(browser.extra()).toEqual([]);
  });

  it('that went away before the list came gives back what it asked for', async () => {
    let allow!: (ok: boolean) => void;
    const made = attach({ answer: () => new Promise<boolean>((done) => (allow = done)) });
    await settle();
    click('attach-page');
    expect(page()).toContain('Working.');
    clear();
    allow(true);
    await settle();
    expect(made.browser.extra()).toEqual([]);
  });

  it('that went away while the pages were read puts nothing into the chat', async () => {
    let finish!: (v: unknown) => void;
    const { browser, sendFile } = await opened({ read: () => new Promise((done) => (finish = done)) });
    tick(0);
    click('attach-chosen');
    await settle();
    clear();
    finish({ title: 't', url: 'https://one.example.org/a', text: 'all', cut: false });
    await settle();
    expect(sendFile).not.toHaveBeenCalled();
    expect(browser.extra()).toEqual([]);
  });
});

describe('a step card', () => {
  it('uses the paths of the task when the card names none of its own', () => {
    setPathStyle('windows');
    show(CardItem, { card: card({ summary: 'Write a/b.txt', paths: [] }), paths: ['a/b.txt'] });
    expect(words('card-summary')).toBe('Write a\\b.txt');
    expect(one('card')?.dataset['pathsFrom']).toBe('task');
  });

  it('lists what it found, without a sentence when the app sent none', () => {
    show(CardItem, { card: card({ tool: 'fs.list', detail: { kind: 'list', items: ['one', 'two'] } }) });
    expect(one('card-detail')).toBeNull();
    expect(one('card-items')?.querySelectorAll('li')).toHaveLength(2);
  });

  it('shows a difference as lines, with hidden characters as codes', () => {
    show(CardItem, { card: card({ detail: { kind: 'diff', text: '+new\u{200B}line\n-old' } }) });
    expect(one('card-detail')?.textContent).toContain('+new\\u{200B}line');
    expect(one('card-detail')?.querySelectorAll('.diff-add, .diff-del')).toHaveLength(2);
  });

  it('shows the exact exchange with the chat only when asked', () => {
    show(CardItem, { card: card({ raw: 'raw \u{202E} text' }) });
    expect(one('card-raw')).toBeNull();
    const toggle = document.querySelector('button');
    toggle?.click();
    flushSync();
    expect(one('card-raw')?.textContent).toBe('raw \\u{202E} text');
    expect(toggle?.getAttribute('aria-expanded')).toBe('true');
    toggle?.click();
    flushSync();
    expect(one('card-raw')).toBeNull();
  });
});

describe('a command to allow', () => {
  const base: CommandPreview = { line: 'make', program: 'make', args: [], background: false, wait_secs: 30, at_limit: 'stop' };

  it.each<[Partial<CommandPreview>, string]>([
    [{}, 'after that it is stopped'],
    [{ at_limit: 'background' }, 'goes on in the background'],
    [{ background: true }, 'runs in the background. Galamay waits 30 s before'],
    [{ background: true, limit_secs: 90 }, 'stopped after 1 min 30 s'],
  ])('says how long it runs (%o)', (more, said) => {
    show(CommandView, { command: { ...base, ...more }, folder: null });
    expect(words('command-how')).toContain(said);
    expect(page()).toContain('None.');
    expect(one('command-folder')).toBeNull();
  });

  it.each([
    ['yes', 'Text'],
    ['yes\nrm -r x', 'Text, 2 lines'],
  ])('typed into a running program says how much text it is (%o)', (line, head) => {
    show(CommandView, { command: { ...base, line, input: 'p1' }, folder: '/home/u' });
    expect(page()).toContain('Type into a running command.');
    expect([...document.querySelectorAll('dt')].map((d) => d.textContent)).toContain(head);
    expect(all('command-arg')).toHaveLength(0);
    expect(words('command-folder')).toBe('/home/u');
  });
});

describe('a question to be sure', () => {
  const props = { question: 'Sure?', confirmLabel: 'Do it', testid: 'q' };

  it('starts on the safe answer, which Escape gives too', () => {
    const onconfirm = vi.fn();
    const oncancel = vi.fn();
    show(Confirm, { ...props, onconfirm, oncancel });
    expect(document.activeElement?.textContent).toBe('Cancel');
    send(document.activeElement as Element, key('keydown', 'Enter'));
    send(document.body, key('keydown', 'Escape'));
    send(window, key('keydown', 'Escape'));
    expect(oncancel).not.toHaveBeenCalled();
    send(one('q-yes') as Element, key('keydown', 'Escape'));
    expect(oncancel).toHaveBeenCalledTimes(1);
    expect(onconfirm).not.toHaveBeenCalled();
  });

  it('can be answered neither way while the action runs, and needs no test name', () => {
    const onconfirm = vi.fn();
    const oncancel = vi.fn();
    const live = show(Confirm, { question: 'Sure?', confirmLabel: 'Do it', busy: true, changesFiles: false, onconfirm, oncancel });
    const buttons = [...document.querySelectorAll('button')];
    expect(buttons.map((b) => b.disabled)).toEqual([true, true]);
    for (const b of buttons) b.click();
    send(buttons[0] as Element, key('keydown', 'Escape'));
    expect([onconfirm.mock.calls.length, oncancel.mock.calls.length]).toEqual([0, 0]);
    live['busy'] = false;
    flushSync();
    buttons[1]?.click();
    expect(onconfirm).toHaveBeenCalledTimes(1);
  });
});

describe('Undo', () => {
  const done = (more: Partial<TaskView> = {}): TaskView => task({ state: 'done', undoable: 3, ...more });

  it('names how many changes it takes back', () => {
    show(UndoTask, { task: done(), connected: true, undo: noop });
    click('undo');
    expect(words('undo-confirm')).toContain('Undo all 3 changes this task made?');
    expect(words('undo-confirm-yes')).toBe('Undo 3 changes');
  });

  it('cannot be asked for while the app is away or an undo runs', () => {
    const live = show(UndoTask, { task: done(), connected: false, undo: noop });
    expect(button('undo').disabled).toBe(true);
    live['connected'] = true;
    live['task'] = done({ undo: { pending: true } });
    flushSync();
    expect(button('undo').disabled).toBe(true);
  });

  it('of an earlier task says how that task ended and what became of it', () => {
    const undo = vi.fn();
    show(EarlierTasks, {
      tasks: [
        done({ task: 'a', gone: true }),
        done({ task: 'b', state: 'failed', undoable: 1 }),
        done({ task: 'c', state: 'stopped', undoable: 0, undo: { pending: true } }),
        done({ task: 'd', undoable: 0, undo: { pending: false, restored: 2 } }),
        done({ task: 'e', undoable: 0, undo: { pending: false } }),
      ],
      connected: true,
      undo,
    });
    const rows = all('earlier-task').map((r) => r.textContent.replace(/\s+/g, ' ').trim());
    expect(rows[0]).not.toContain('Done');
    expect(rows[1]).toContain('1 change that can be undone');
    expect(rows[2]).toContain('Undoing the changes of this task.');
    expect(rows[3]).toContain('Restored 2 changes.');
    expect(rows[4]).toContain('Restored 0 changes.');
    expect(all('earlier-undo')).toHaveLength(1);
    click('earlier-undo');
    click('earlier-undo-confirm-yes');
    expect(undo).toHaveBeenCalledExactlyOnceWith('b');
  });

  it('writes when an earlier task ended the way the chosen language writes a time', () => {
    const at = Date.UTC(2020, 0, 2, 15, 4);
    const said = (code: string): string => new Date(at).toLocaleTimeString(code, { hour: '2-digit', minute: '2-digit' });
    setLanguage('de', {});
    show(EarlierTasks, { tasks: [done({ updatedAt: at })], connected: true, undo: noop });
    expect(words('earlier-task')).toContain(said('de'));
  });

  it('shows nothing where there is no earlier task', () => {
    show(EarlierTasks, { tasks: [], connected: true, undo: noop });
    expect(one('earlier-tasks')).toBeNull();
  });
});

describe('a task', () => {
  const view = (t: TaskView, more: Record<string, unknown> = {}) => show(TaskPanel, { task: t, connected: true, session: 'S', decide: noop, stop: noop, undo: noop, ...more });

  it('that has not started says so and has no steps', () => {
    view(task({ state: null }));
    expect(one('task')?.dataset['state']).toBe('');
    expect(page()).toContain('No steps yet.');
  });

  it('from before a reconnect says it is being checked, or waits for the app', () => {
    const live = view(task({ session: 'old' }));
    expect(words('task-checking')).toContain('Checking with the Galamay app');
    live['connected'] = false;
    flushSync();
    expect(words('task-checking')).toContain('The Galamay app is not connected.');
  });

  it('names what could not be undone, and how many more', () => {
    view(
      task({
        state: 'done',
        reason: 'Because of c/d.',
        error: 'It stopped.',
        errorCode: 'internal',
        earlier: 1,
        paths: ['c/d'],
        undo: { pending: false, restored: 1, failed: [{ step: 2, path: 'c/d', reason: 'c/d changed since' }], moreFailed: 4 },
      }),
    );
    expect(words('undo-restored')).toBe('Restored 1 change.');
    expect(words('undo-failed')).toContain('Step 2');
    expect(page()).toContain('Could not undo 5 changes:');
    expect(words('undo-more-failed')).toContain('4 more changes');
    expect(words('earlier-steps')).toContain('1 earlier step is');
    expect(one('task-error')?.dataset['code']).toBe('internal');
  });

  it('says while its changes are taken back, and when none were restored', () => {
    const live = view(task({ state: 'done', undo: { pending: true } }));
    expect(words('undo-report')).toBe('Undoing the changes of this task.');
    live['task'] = task({ state: 'done', error: 'x', undo: { pending: false } });
    flushSync();
    expect(words('undo-restored')).toBe('Restored 0 changes.');
    expect(one('undo-failed')).toBeNull();
  });

  it('offers Stop for a running call of a server only while the task runs, and only where the panel can', () => {
    const running = card({ tool: 'mcp.a.b', status: 'running' });
    const stopCall = vi.fn();
    const live = view(task({ cards: [running] }), { stopCall });
    click('stop-call');
    expect(stopCall).toHaveBeenCalledExactlyOnceWith('a');
    live['task'] = task({ state: 'done', cards: [running] });
    flushSync();
    expect(one('stop-call')).toBeNull();
    clear();
    view(task({ cards: [running] }));
    expect(one('stop-call')).toBeNull();
  });

  it('keeps the earlier steps drawn when only the steps changed', () => {
    const live = view(task({ paths: ['a/b'], cards: [card({ summary: 'Write a/b', paths: [] })] }));
    const before = one('card-summary');
    live['task'] = task({ paths: ['a/b'], cards: [card({ summary: 'Write a/b', paths: [] })] });
    flushSync();
    expect(one('card-summary')).toBe(before);
  });

  it('names the paths of its open request in its reason', () => {
    setPathStyle('windows');
    view(waiting([call('a', { effects: [{ op: 'write', path: 'x/y' }] })], { reason: 'Waiting for x/y.' }));
    expect(words('task-reason')).toBe('Waiting for x\\y.');
  });
});

describe('a request to allow, in its rarer forms', () => {
  const request = (calls: ReturnType<typeof call>[], more: Partial<Request> = {}) => show(ApprovalView, { approval: { calls, sent: {}, ...more }, connected: true, decide: noop });

  it('says when the app listed no paths', () => {
    request([call('a', { effects: [] })]);
    expect(words('approval-effects')).toContain('The app did not list the paths for this request.');
  });

  it('shows what a folder holds and what a file gets also where no one change carries it', () => {
    const contents = { files: 2, folders: 1, bytes: 3, sample: [], more: 0, complete: true };
    const content: Content = { kind: 'new', added: 1, removed: 0, complete: true, lines: [{ op: 'add', new: 1, text: 'x' }] };
    request([call('a', { effects: [{ op: 'write', path: '/a' }, { op: 'write', path: '/b' }], contents, content })]);
    expect(all('approval-contents')).toHaveLength(1);
    expect(all('approval-content')).toHaveLength(1);
    expect(words('approval-effects')).toContain('Create the file /a');
    expect(page()).toContain('What will change (2 items)');
  });

  it('shows a command that names no folder', () => {
    request([call('a', { tool: 'cmd.run', risk: 'run', effects: [], command: { line: 'ls', program: 'ls', args: [], background: false, wait_secs: 1, at_limit: 'stop' } })]);
    expect(one('approval-command')).not.toBeNull();
    expect(one('command-folder')).toBeNull();
  });

  it('shows rows with no shared reason where the app gave none', () => {
    const folder = (id: string): ReturnType<typeof call> => call(id, { tool: 'fs.mkdir', reason: '', effects: [{ op: 'mkdir', path: `/home/u/${id}` }] });
    request([folder('a'), folder('b'), folder('c')]);
    expect(words('rows-note')).toBe('Each of them makes a folder, or copies or moves one file without replacing anything. All of that can be undone.');
    expect(all('row-reason')).toHaveLength(0);
  });

  it('leaves the reason and the reversibility out of words that are not there', () => {
    request([call('a', { reason: '', reversible: false })]);
    expect(page()).toContain('Cannot be undone');
    expect(page()).not.toContain('Why it asks');
  });
});

describe('the details of a change', () => {
  it('counts a changed file in whole sentences, with gaps and file headings', () => {
    const content: Content = {
      kind: 'diff',
      added: 1,
      removed: 2,
      complete: false,
      lines: [
        { op: 'gap', text: 'File a.txt' },
        { op: 'del', old: 3, text: 'gone' },
        { op: 'del', text: 'no number' },
        { op: 'add', new: 3, text: 'new' },
        { op: 'same', new: 4, text: 'kept' },
        { op: 'gap', text: '5 lines' },
      ],
    };
    show(FileContent, { content });
    expect(words('content-counts')).toBe('1 line added, 2 lines removed.');
    expect(words('content-file')).toBe('File a.txt');
    expect(words('content-lines')).toContain('Removed: no number');
    expect(one('content-incomplete')).not.toBeNull();
  });

  it.each([
    [1, 1, '1 line added, 1 line removed.'],
    [2, 1, '2 lines added, 1 line removed.'],
    [3, 4, '3 lines added, 4 lines removed.'],
  ])('%d added and %d removed', (added, removed, said) => {
    show(FileContent, { content: { kind: 'summary', added, removed, complete: true, lines: [] } });
    expect(words('content-counts')).toBe(said);
    expect(one('content-summary')).not.toBeNull();
    expect(one('content-incomplete')).toBeNull();
  });

  it('shows no empty list for a new file of no lines', () => {
    show(FileContent, { content: { kind: 'new', added: 0, removed: 0, complete: true, lines: [] } });
    expect(words('content-counts')).toBe('0 lines in the new file.');
    expect(one('content-lines')).toBeNull();
  });

  it.each([
    [1, true, '1 file and 1 folder'],
    [1, false, 'at least 1 file and 1 folder'],
    [2, false, 'at least 1 file and 2 folders'],
  ])('a folder with %d folders (counted whole: %o)', (folders, complete, said) => {
    show(FolderContents, { contents: { files: 1, folders, bytes: 10, sample: [], more: 0, complete } });
    expect(words('contents-counts')).toContain(said);
    expect(one('contents-incomplete') !== null).toBe(!complete);
    expect(one('contents-sample')).toBeNull();
  });

  it.each([
    [['a'], 'and 2 more entries not listed here.'],
    [[], 'and 2 more entries.'],
  ])('says how much of a folder is not listed', (sample, said) => {
    show(FolderContents, { contents: { files: 3, folders: 1, bytes: 10, sample, more: 2, complete: true } });
    expect(words('contents-more')).toBe(said);
  });

  it.each([
    [{ read_only: true, destructive: false }, 'this tool only reads.'],
    [{ read_only: false, destructive: false }, 'does not delete or overwrite them'],
  ])('passes on what a server says of its tool (%o)', (hints, said) => {
    show(ExternalView, { external: { server: 's', tool: 't', arguments: '{}', complete: false, ...hints } });
    expect(words('external-hint')).toContain(said);
    expect(one('external-incomplete')).not.toBeNull();
  });

  it('a long path can be opened and closed again', () => {
    const value = `/home/u/${'x'.repeat(400)}`;
    show(PathText, { value });
    const toggle = document.querySelector('button');
    toggle?.click();
    flushSync();
    expect(toggle?.textContent.trim()).toBe('Show less');
    toggle?.click();
    flushSync();
    expect(toggle?.textContent.trim()).toContain('Show all');
  });

  it('a long text can be opened and closed again, and a short one has no button', () => {
    show(SafeText, { value: 'y'.repeat(700) });
    const toggle = document.querySelector('button');
    expect(toggle?.textContent.trim()).toBe('Show all 700 characters');
    toggle?.click();
    flushSync();
    expect(toggle?.textContent.trim()).toBe('Show less');
    expect(document.querySelector('.rest.folded')).toBeNull();
    clear();
    show(SafeText, { value: 'short', testid: 's' });
    expect(document.querySelector('button')).toBeNull();
  });
});

describe('the lists of the panel', () => {
  it('keeps the time of a running command going and leaves a finished one, with no timer of its own', async () => {
    vi.setSystemTime(50_000);
    const list = [
      { id: 'p1', command: 'sleep', running: true, state: 'running', started_at: 0, running_ms: 1000 },
      { id: 'p2', command: 'true', running: false, state: 'ended', started_at: 0, running_ms: 2000 },
    ];
    const live = show(ProcessesStrip, { processes: { at: 50_000, list }, stop: noop });
    await vi.advanceTimersByTimeAsync(4000);
    flushSync();
    expect(all('process-time').map((t) => t.textContent)).toEqual(['5 s', '2 s']);
    live['processes'] = { at: 90_000, list: list.slice(1) };
    flushSync();
    expect(vi.getTimerCount()).toBe(0);
    live['processes'] = { at: 0, list: [] };
    flushSync();
    expect(one('processes')).toBeNull();
  });

  it('a list of prompts that runs empty takes no insert', () => {
    const oninsert = vi.fn();
    const live = show(PromptList, { prompts: [{ name: 'a', line: 'A' }], oninsert });
    live['prompts'] = [];
    flushSync();
    expect(all('prompt-insert')).toHaveLength(0);
    expect(page()).toContain('Your prompts (0)');
  });
});

describe('the switches', () => {
  const site = { id: 'mock', name: 'Mock chat' };
  const spies = () => ({ onmode: vi.fn(), onswitch: vi.fn(), onuse: vi.fn(), oncollapse: vi.fn(), onagain: vi.fn(), onskipcard: vi.fn(), onpacing: vi.fn() });
  const settings = (more: Partial<Settings> = {}): Settings => ({ ...defaultSettings(), ...more });
  const view = (more: Record<string, unknown> = {}) => {
    const on = spies();
    const live = show(Switches, { settings: settings(), site, chat: { inUse: true }, ...on, ...more });
    return { on, live };
  };
  const pace = (value: string): void => {
    const input = one('pacing') as HTMLInputElement;
    input.value = value;
    send(input, new Event('change', { bubbles: true }));
  };

  it('keeps the pace between none and a minute, and takes nothing that is no number', () => {
    const { on } = view();
    for (const value of ['90', '-3', '1.5', '', 'e']) pace(value);
    expect(on.onpacing.mock.calls).toEqual([
      [60_000, 'mock'],
      [0, 'mock'],
      [1500, 'mock'],
    ]);
  });

  it('has no pace and no Skip switch where the panel cannot set them, and none for a site switched off', () => {
    view({ onpacing: undefined, onskipcard: undefined });
    expect(one('pacing')).toBeNull();
    expect(one('switch-skip-card')).toBeNull();
    clear();
    view({ settings: settings({ offSites: ['mock'] }) });
    expect(one('site-off-note')).not.toBeNull();
    expect(one('pacing')).toBeNull();
    expect(one('instructions-again')).toBeNull();
  });

  const waits = (more: Partial<Settings>, t: TaskView) => show(UseHere, { settings: settings(more), site, chat: { inUse: false }, task: t, onuse: noop });

  it.each([
    [{ mode: 'off' as const }, 'switched off in the browser'],
    [{ mode: 'ask' as const }, 'Choose Use Galamay in this chat'],
    [{ mode: 'every' as const, offSites: ['mock'] }, 'switched off in the browser'],
  ])('says why a task waits for this chat (%o)', (more, said) => {
    waits(more, task({ state: 'paused' }));
    expect(words('switched-off-task')).toContain(said);
  });

  it.each([task({ state: 'done' }), task({ gone: true }), task({ state: 'failed' })])('says nothing for a task that waits for nothing (%o)', (t) => {
    waits({ mode: 'off' }, t);
    expect(one('switched-off-task')).toBeNull();
  });

  it('on a tab of no supported site has only the three ways of working', () => {
    view({ site: null, chat: null });
    expect(one('switch-site')).toBeNull();
    expect(one('pacing')).toBeNull();
    expect(one('use-chat')).toBeNull();
  });
});

describe('the words around the rest', () => {
  it('a glyph with a name is read out, one without is not', () => {
    show(Glyph, { name: 'done', label: 'Finished', size: 24 });
    expect(document.querySelector('svg')?.getAttribute('aria-label')).toBe('Finished');
    expect(document.querySelector('svg')?.getAttribute('role')).toBe('img');
    clear();
    show(Glyph, { name: 'done' });
    expect(document.querySelector('svg')?.getAttribute('aria-hidden')).toBe('true');
  });

  it('About says the version is unknown where the browser does not tell it', () => {
    const onback = vi.fn();
    show(InfoView, { view: 'about', onback });
    expect(words('about-version')).toBe('unknown');
    click('info-back');
    expect(onback).toHaveBeenCalledTimes(1);
  });

  it('About says how the extension stays up to date: with the app from its folder, by hand from a release', () => {
    for (const [version_name, says] of [[`1.2.0${FROM_APP}`, 'It stays up to date with the Galamay app.'], [undefined, 'does not update by itself']] as const) {
      vi.stubGlobal('chrome', { runtime: { getManifest: () => ({ version: '1.2.0', version_name }) } });
      show(InfoView, { view: 'about', onback: vi.fn() });
      expect(words('about-version')).toBe('1.2.0');
      expect(words('about-updates')).toContain(says);
      clear();
      vi.unstubAllGlobals();
    }
  });

  it('the state of the link has no buttons where the page gives them nothing to do', () => {
    show(LinkStatusLine, { status: { kind: 'not_paired' } });
    expect(document.querySelector('button')).toBeNull();
    clear();
    show(LinkStatusLine, { status: { kind: 'app_not_found', retryInMs: 0, found: 'other_app' } });
    expect(document.querySelector('button')).toBeNull();
    expect(one('link-status')?.dataset['found']).toBe('other_app');
  });

  it('a limit of the chat with every tool on names none as off', () => {
    show(ChatLimitsLine, { limits: { access: 'full', plan: true, off: [] } });
    expect(one('chat-limits-off')).toBeNull();
    expect(one('chat-limits')?.dataset['plan']).toBe('true');
  });
});

describe('small ends of the helpers', () => {
  it('a port that is already gone when the page closes it is closed all the same', async () => {
    const b = panelBrowser();
    const link = connectBackground(noop);
    b.last().drop();
    link.close();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(b.ports).toHaveLength(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('a carriage return alone is a line break, never a character on screen', () => {
    expect(piecesText(proseParts('a\rb'))).toBe('a\nb');
  });
});
