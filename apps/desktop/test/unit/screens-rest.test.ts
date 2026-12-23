// What the smaller screens and the window's own parts do when something does
// not work, or when less is known than usual: Home, History, Sites, Skills,
// Help, About, Pairing, the questions on closing and quitting, the title bar
// and the whole window.
import { flushSync } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import App from '../../src/App.svelte';
import SelfCheck from '../../src/lib/components/SelfCheck.svelte';
import { AppFailure } from '../../src/lib/backend.ts';
import TitleBar from '../../src/lib/components/TitleBar.svelte';
import { SELF_CHECK_WORDS } from '../../src/lib/text.ts';
import AboutScreen from '../../src/screens/AboutScreen.svelte';
import CloseNotice from '../../src/screens/CloseNotice.svelte';
import HelpScreen from '../../src/screens/HelpScreen.svelte';
import HistoryScreen from '../../src/screens/HistoryScreen.svelte';
import LookScreen from '../../src/screens/LookScreen.svelte';
import PairingScreen from '../../src/screens/PairingScreen.svelte';
import QuitNotice from '../../src/screens/QuitNotice.svelte';
import SitesScreen from '../../src/screens/SitesScreen.svelte';
import SkillsScreen from '../../src/screens/SkillsScreen.svelte';
import StartFailure from '../../src/screens/StartFailure.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import type { Screen } from '../../src/lib/state.svelte.ts';
import type { RecoveredStep, Snapshot, StatusView } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, chatLabel, click, fakeClipboard, proc, render, row, scope, settle, snapshot, started, status, type FakeBackend } from './helpers.ts';

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
const words = (el: Element): string => el.textContent.replace(/\s+/g, ' ').trim();
const refused = { code: 'failed', message: 'That did not work.' };

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

async function ready(over: Partial<Snapshot> = {}, before: (b: FakeBackend) => void = () => {}) {
  const s = await started(snapshot(over));
  before(s.backend);
  return s;
}

/** Shows the failure by its words, then puts it away. */
async function seenAndClosed(t: ParentNode, id: string): Promise<void> {
  expect(byTestId(t, id).textContent).toContain(refused.message);
  await press(buttonByText(byTestId(t, id), 'Dismiss'));
  expect(absent(t, id)).toBe(true);
}

describe('A small action that does not work is said, and the word can be put away', () => {
  it('opening the project page from About', async () => {
    const { app, backend } = await ready();
    const { target } = render(AboutScreen, { app });
    backend.openProjectPage.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'about-page'));
    await seenAndClosed(target, 'about-error');
  });

  it('opening a chat site', async () => {
    const { app, backend } = await ready({}, (b) => b.sitesOverview.mockResolvedValue({ sites: [{ id: 'grok', name: 'Grok' }], chats: [], probes: [] }));
    const { target } = render(SitesScreen, { app });
    await settle();
    backend.openSite.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'site-open'));
    expect(backend.openSite).toHaveBeenCalledWith('grok');
    await seenAndClosed(target, 'sites-error');
  });

  it('opening the skills folder, or one skill', async () => {
    const { app, backend } = await ready({}, (b) =>
      b.skills.mockResolvedValue([{ name: 'review', description: '', source: 'user', folder: '/s/review', enabled: true, problem: null, broken: false }]),
    );
    const { target } = render(SkillsScreen, { app });
    await settle();
    backend.openSkillsFolder.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'skills-open-folder'));
    await seenAndClosed(target, 'skills-error');
    backend.openSkillFolder.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'skill-open'));
    expect(backend.openSkillFolder).toHaveBeenCalledWith('/s/review');
    await seenAndClosed(target, 'skills-error');
  });

  it('running the self-check', async () => {
    const { app, backend } = await ready();
    const { target } = render(SelfCheck, { app, go: vi.fn() });
    backend.selfCheck.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'self-check-run'));
    await seenAndClosed(target, 'self-check-error');
    expect(byTestId<HTMLButtonElement>(target, 'self-check-run').disabled).toBe(false);
  });

  it('keeping a choice of look', async () => {
    const { app, backend } = await ready();
    const { target } = render(LookScreen, { app });
    backend.setLook.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'look-text-large'));
    await seenAndClosed(target, 'look-error');
  });
});

describe('Home', () => {
  const origin = 'chrome-extension://abcdefghijklmnopabcdefghijklmnop';

  async function home(over: Partial<StatusView>, snap: Partial<Snapshot> = {}) {
    const s = await ready({ status: status(over), ...snap });
    const shown = render(StatusScreen, { app: s.app, go: vi.fn() });
    await settle();
    return { ...s, ...shown };
  }

  it('says which browser cannot connect also when the paired one is not named', async () => {
    for (const other of ['firefox', 'chromium'] as const) {
      const { target } = await home({ paired_origin: origin, connected: false, other_browser: other });
      expect(words(target)).toContain('is paired with another one');
    }
    const { target } = await home({ paired_origin: origin, connected: false });
    expect(words(target)).toContain('Open the browser with the Galamay extension.');
  });

  it('names the paired browser when nothing else names the pairing', async () => {
    const paired = { name: null, paired_at: 0, client: { browser: 'Brave', browser_version: '147', platform: 'Windows' } };
    const { target } = await home({ paired_origin: origin, connected: false, paired: paired as never });
    expect(words(byTestId(target, 'status-paired-with'))).toContain('Paired with the extension in');
    const plain = await home({ paired_origin: origin, connected: true, ext_version: null });
    expect(words(byTestId(plain.target, 'status-paired-with'))).toBe('Paired with the extension');
  });

  it('keeps a chat that works apart with its model, and says when stopping a task did not work', async () => {
    const chat = chatLabel({ model: 'Fast' });
    const { target, backend } = await home(
      { paired_origin: origin, connected: true },
      { history: [row({ state: 'running', live: true, goal: null, chat })], scopes: [scope()] },
    );
    expect(byTestId(target, 'chat-model').textContent).toBe('Model: Fast');
    expect(words(byTestId(target, 'live-task'))).toContain('No request was recorded');
    backend.stopTask.mockRejectedValueOnce(refused);
    await press(buttonByText(byTestId(target, 'live-task'), 'Stop this task'));
    expect(words(target)).toContain(refused.message);
    await press(buttonByText(target.querySelector('[role="alert"]') as Element, 'Dismiss'));
    expect(target.querySelector('[role="alert"]')).toBeNull();
  });

  it('lists finished tasks, also one without a request', async () => {
    const { target } = await home({ paired_origin: origin, connected: true }, { history: [row({ goal: null })], scopes: [scope()] });
    expect(words(byTestId(target, 'lately'))).toContain('No request was recorded');
  });
});

const recovered = (over: Partial<RecoveredStep> = {}): RecoveredStep =>
  ({ task: 't1', step: 1, tool: 'fs.write', status: 'done', summary: 'Write notes.txt', note: 'It was written.', ...over });

describe('History', () => {
  it('names the chat of a task interrupted by a crash, and finds rows by state and site', async () => {
    const history = [row({ task: 't1', state: 'failed', chat: chatLabel(), tab: null }), row({ task: 't2', goal: null, state: 'done', steps: 0 })];
    const { app } = await ready({ history, recovery: { steps: [recovered(), recovered({ task: 't9', step: 2, tool: 'mcp.a.b' })] } });
    const { target } = render(HistoryScreen, { app });
    await settle();
    expect(byTestId(target, 'recovery-chat').textContent).toContain('Grok');
    expect(words(byTestId(target, 'recovery'))).toContain('A task without a recorded request');
    const pick = (id: string, value: string): void => {
      const box = byTestId<HTMLSelectElement>(target, id);
      box.value = value;
      box.dispatchEvent(new Event('change', { bubbles: true }));
      flushSync();
    };
    pick('history-state', 'failed');
    expect(allByTestId(target, 'history-row').map((r) => r.dataset['task'])).toEqual(['t1']);
    pick('history-state', 'all');
    pick('history-site', 'grok');
    expect(allByTestId(target, 'history-row').map((r) => r.dataset['task'])).toEqual(['t1']);
  });
});

describe('Help', () => {
  it('leads to each place it speaks of', async () => {
    const { app } = await ready({ status: status({ paired_origin: null }), scopes: [] });
    const go = vi.fn<(s: Screen) => void>();
    const { target } = render(HelpScreen, { app, go });
    await settle();
    for (const button of target.querySelectorAll<HTMLButtonElement>('button.btn')) click(button);
    expect(go.mock.calls.map(([s]) => s)).toEqual(['pairing', 'folders', 'sites', 'history', 'servers', 'schedules']);
  });

  it('copies each thing to ask as it is written', async () => {
    const copied = fakeClipboard();
    const { app } = await ready();
    const { target } = render(HelpScreen, { app, go: vi.fn() });
    const asks = [...target.querySelectorAll('li q')];
    for (const ask of asks) await press(ask.parentElement?.querySelector('button') as Element);
    expect(copied).toEqual(asks.map((q) => q.textContent));
    expect(copied.length).toBeGreaterThan(5);
  });

  it('says what is done already instead of offering it again', async () => {
    const { app } = await ready({ status: status({ paired_origin: 'chrome-extension://abcdefghijklmnopabcdefghijklmnop' }), scopes: [scope()] });
    const { target } = render(HelpScreen, { app, go: vi.fn() });
    expect(words(byTestId(target, 'guide-steps'))).not.toContain('Go to pairing');
    expect(words(byTestId(target, 'guide-steps'))).not.toContain('Go to folders');
  });
});

describe('Pairing', () => {
  it('shows nothing to act on before the state is known', async () => {
    const { app } = await ready();
    app.status = null;
    const { target } = render(PairingScreen, { app });
    expect(absent(target, 'start-pairing')).toBe(true);
    expect(absent(target, 'paired')).toBe(true);
  });

  it('says why the project page did not open', async () => {
    const { app, backend } = await ready({ status: status({ paired_origin: null }) });
    const { target } = render(PairingScreen, { app });
    backend.openProjectPage.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'pairing-project-page'));
    await seenAndClosed(target, 'pairing-page-error');
  });
});

describe('The question on closing the window', () => {
  it('gives the focus back on Cancel, and answers nothing', async () => {
    const before = document.createElement('button');
    document.body.appendChild(before);
    before.focus();
    const { app, backend } = await ready();
    app.closeAsked = true;
    const { target } = render(CloseNotice, { app });
    await settle();
    expect(document.activeElement).toBe(byTestId(target, 'close-hide'));
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    expect(app.closeAsked).toBe(true);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(app.closeAsked).toBe(false);
    expect(document.activeElement).toBe(before);
    expect(backend.answerClose).not.toHaveBeenCalled();
  });

  it('cannot be left while the answer is being carried out', async () => {
    const { app, backend } = await ready();
    app.closeAsked = true;
    backend.answerClose.mockImplementation(() => new Promise(() => undefined));
    const { target } = render(CloseNotice, { app });
    await press(byTestId(target, 'close-quit'));
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(app.closeAsked).toBe(true);
  });
});

describe('The question on quitting with processes running', () => {
  it('stays, says why and lets the user try again when quitting did not work', async () => {
    const { app, backend } = await ready({ processes: [proc()] });
    app.quitAsked = true;
    const { target } = render(QuitNotice, { app });
    await settle();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab' }));
    backend.quitApp.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'quit-yes'));
    expect(byTestId(target, 'quit-error').textContent).toContain(refused.message);
    expect(byTestId<HTMLButtonElement>(target, 'quit-yes').disabled).toBe(false);
  });

  it('cannot be cancelled once quitting is under way', async () => {
    const { app, backend } = await ready({ processes: [proc()] });
    app.quitAsked = true;
    backend.quitApp.mockImplementation(() => new Promise(() => undefined));
    const { target } = render(QuitNotice, { app });
    await press(byTestId(target, 'quit-yes'));
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(app.quitAsked).toBe(true);
  });
});

describe('The screen shown when Galamay could not start', () => {
  it('can quit, and is empty when the engine has not failed', async () => {
    const { app, backend } = await ready({ engine: { state: 'failed', kind: 'other', message: 'No.', detail: 'why' } as never });
    const { target } = render(StartFailure, { app });
    await press(buttonByText(target, 'Quit Galamay'));
    expect(backend.quitApp).toHaveBeenCalled();
    app.engine = { state: 'running' } as never;
    flushSync();
    expect(absent(target, 'failure-title')).toBe(true);
  });
});

describe('The title bar', () => {
  it.each([
    ['starting', 'Starting'],
    ['stopped', 'Quitting'],
    ['running', 'Not connected'],
    ['failed', ''],
  ])('says how things stand while the engine is %s', async (state, said) => {
    const { app } = await ready({ status: status({ connected: false }) });
    app.engine = { state } as never;
    const { target } = render(TitleBar, { app });
    expect(words(byTestId(target, 'connection'))).toBe(said);
  });
});

describe('The window', () => {
  it('shows each page it is sent to, and tells the arm how far the page has scrolled', async () => {
    const { app } = await ready();
    const { target } = render(App, { app });
    await settle();
    for (const screen of ['schedules', 'skills', 'sites', 'help', 'about', 'look', 'processes', 'servers'] as const) {
      app.screen = screen;
      await settle();
      expect(target.querySelector('main h1')).not.toBeNull();
    }
    const page = target.querySelector('main') as HTMLElement;
    Object.defineProperty(page, 'scrollTop', { value: 120, configurable: true });
    page.dispatchEvent(new Event('scroll'));
    await settle();
    app.screen = 'status';
    await settle();
    expect(target.querySelector('main h1')).not.toBeNull();
  });
});

describe('Less usual states', () => {
  it('the self-check says all is well when every line is', async () => {
    const { app, backend } = await ready();
    backend.selfCheck.mockResolvedValue([{ check: 'engine', state: 'ok', detail: 'It runs.' }] as never);
    const { target } = render(SelfCheck, { app, go: vi.fn() });
    await press(byTestId(target, 'self-check-run'));
    expect(byTestId(target, 'self-check-summary').textContent.trim()).toBe(SELF_CHECK_WORDS.fine);
  });

  it('the language box stays on the system when another could not be set', async () => {
    const { app, backend } = await ready();
    app.language = null;
    const { target } = render(LookScreen, { app });
    backend.setLanguage.mockRejectedValueOnce(refused);
    const box = byTestId<HTMLSelectElement>(target, 'language');
    box.value = 'de';
    box.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
    expect(box.value).toBe('');
    await seenAndClosed(target, 'look-error');
  });

  it('a skill keeps its box when the settings are lost while it is switched', async () => {
    const { app, backend } = await ready({}, (b) =>
      b.skills.mockResolvedValue([{ name: 'review', description: '', source: 'user', folder: '/s/review', enabled: true, problem: null, broken: false }]),
    );
    const { target } = render(SkillsScreen, { app });
    await settle();
    backend.setWorkstyleSettings.mockImplementationOnce(() => {
      app.workstyleSettings = null;
      return Promise.reject(AppFailure.from(refused));
    });
    await press(byTestId(target, 'skill-on'));
    expect(byTestId<HTMLInputElement>(target, 'skill-on').checked).toBe(true);
    await seenAndClosed(target, 'skills-error');
  });

  it('the questions on closing and quitting speak for Windows there, and give the focus to nothing that left', async () => {
    const gone = document.createElement('button');
    document.body.appendChild(gone);
    gone.focus();
    const { app } = await ready({ path_style: 'windows', processes: [proc()] });
    const closing = render(CloseNotice, { app });
    expect(words(closing.target)).toContain('at the bottom right of the screen');
    closing.destroy();
    gone.focus();
    app.quitAsked = true;
    render(QuitNotice, { app });
    gone.remove();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(app.quitAsked).toBe(false);
  });
});
