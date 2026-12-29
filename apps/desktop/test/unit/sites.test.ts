// The Sites screen, the tab-in-the-background sentence, the site's mode on
// Status, and the setting that lets an agent switch Gemini between Chat and
// Task.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../src/App.svelte';
import LiveLine from '../../src/lib/components/LiveLine.svelte';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import SitesScreen from '../../src/screens/SitesScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import TaskDetail from '../../src/screens/TaskDetail.svelte';
import { CHAT_STATE_WORDS, CONTROL_MODE_WORDS, SITES_WORDS, TAB_HIDDEN_WORDS } from '../../src/lib/text.ts';
import type { ChatView, HistoryRow, SitesView } from '../../src/lib/types.ts';
import { byTestId, allByTestId, chatLabel, click, probe, render, row, settle, snapshot, started, status } from './helpers.ts';

const SRC = path.resolve(import.meta.dirname, '..', '..', 'src');
const T1 = 't00000000000000a1';

const chat = (over: Partial<ChatView> = {}): ChatView => ({
  tab: 1,
  chat: chatLabel({ site: 'chatgpt', site_name: 'ChatGPT' }),
  state: 'ready',
  present: true,
  hidden: false,
  task_live: false,
  ...over,
});

const view = (over: Partial<SitesView> = {}): SitesView => ({
  sites: [
    { id: 'chatgpt', name: 'ChatGPT' },
    { id: 'gemini', name: 'Gemini' },
  ],
  chats: [],
  probes: [],
  ...over,
});

function text(el: Element): string {
  return el.textContent.replace(/\s+/g, ' ').trim();
}

beforeEach(() => {
  vi.useFakeTimers({ now: 1_765_180_800_000 });
});
afterEach(() => {
  vi.useRealTimers();
});

describe('The Sites screen', () => {
  it('says no browser is connected, and why that matters, when the extension has listed nothing', async () => {
    const { app } = await started(snapshot({ status: status({ connected: false }) }));
    const { target } = render(SitesScreen, { app });
    await settle();
    const none = byTestId(target, 'sites-none');
    expect(none.textContent).toContain(SITES_WORDS.noExtension);
    expect(none.textContent).toContain('works in the browser where the extension is installed');
    expect(target.querySelector('[data-testid="site-row"]')).toBeNull();
  });

  it('lists the sites as the extension gave them, in its order, each with an Open button and no address', async () => {
    const { app, backend } = await started();
    backend.sitesOverview.mockResolvedValue(view());
    const { target } = render(SitesScreen, { app });
    await settle();
    const rows = allByTestId(target, 'site-row');
    expect(rows.map((r) => r.getAttribute('data-site'))).toEqual(['chatgpt', 'gemini']);
    expect(rows.map((r) => text(byTestId(r, 'site-name')))).toEqual(['ChatGPT', 'Gemini']);
    expect(byTestId(rows[0] as HTMLElement, 'site-no-chat').textContent).toBe(SITES_WORDS.noChat);
    expect(byTestId(rows[0] as HTMLElement, 'site-open').getAttribute('aria-label')).toBe('Open a new chat on ChatGPT');
    expect(target.textContent).not.toContain('https://');
  });

  it('Open sends only the id of the site, to the backend, and shows a refusal in words', async () => {
    const { app, backend } = await started();
    backend.sitesOverview.mockResolvedValue(view());
    const { target } = render(SitesScreen, { app });
    await settle();
    click(byTestId(allByTestId(target, 'site-row')[1] as HTMLElement, 'site-open'));
    await settle();
    expect(backend.openSite).toHaveBeenCalledTimes(1);
    expect(backend.openSite).toHaveBeenCalledWith('gemini');
    backend.openSite.mockRejectedValueOnce({ code: 'refused', message: 'Galamay will not open the address the extension gave for this site.' });
    click(byTestId(allByTestId(target, 'site-row')[0] as HTMLElement, 'site-open'));
    await settle();
    expect(byTestId(target, 'sites-error').textContent).toContain('will not open the address');
  });

  it('shows a chat that is open on a site: its state in the chip words, its mode, a hidden tab and the last check', async () => {
    const { app, backend } = await started();
    backend.sitesOverview.mockResolvedValue(
      view({
        chats: [
          chat({ tab: 1, state: 'ready' }),
          chat({ tab: 2, chat: chatLabel({ site: 'gemini', site_name: 'Gemini' }), state: 'message_cap', hidden: true, mode: 'task' }),
          chat({ tab: 3, state: 'busy', present: false }),
        ],
        probes: [probe({ tab: 2, ok: false, at_ms: 1_765_180_800_000 - 60_000 })],
      }),
    );
    const { target } = render(SitesScreen, { app });
    await settle();
    const [gpt, gem] = allByTestId(target, 'site-row') as [HTMLElement, HTMLElement];
    // A tab that is not on the session now is not an open chat.
    expect(allByTestId(gpt, 'site-chat')).toHaveLength(1);
    expect(text(byTestId(gpt, 'site-chat-state'))).toBe('ready');
    expect(text(byTestId(gpt, 'site-chat-check'))).toBe(SITES_WORDS.noCheck);
    expect(text(byTestId(gem, 'site-chat-state'))).toBe(`needs you: ${CHAT_STATE_WORDS.message_cap.needs ?? ''}`);
    expect(text(byTestId(gem, 'site-chat-mode'))).toBe('Task');
    expect(byTestId(gem, 'site-chat-hidden').textContent).toBe(TAB_HIDDEN_WORDS);
    expect(text(byTestId(gem, 'site-chat-check'))).toContain('the page does not look the way Galamay expects');
  });

  it('follows a change of the chats without being asked again by the user', async () => {
    const { app, backend } = await started();
    backend.sitesOverview.mockResolvedValue(view());
    const { target } = render(SitesScreen, { app });
    await settle();
    expect(allByTestId(target, 'site-chat')).toHaveLength(0);
    backend.sitesOverview.mockResolvedValue(view({ chats: [chat()] }));
    backend.emit({ kind: 'engine', event: { event: 'chats_changed' } });
    await settle();
    expect(allByTestId(target, 'site-chat')).toHaveLength(1);
  });

  it('is a section of the window, opened from Help', async () => {
    const { app, backend } = await started();
    backend.sitesOverview.mockResolvedValue(view());
    const { target } = render(App, { app });
    await settle();
    click(byTestId(target, 'tab-settings'));
    click(byTestId(target, 'tab-help'));
    click(byTestId(target, 'guide-sites'));
    await settle();
    expect(app.screen).toBe('sites');
    expect(target.querySelector('[data-testid="site-list"]')).not.toBeNull();
  });
});

describe('A chat whose tab is in the background', () => {
  const waiting = (): HistoryRow =>
    row({ task: T1, state: 'running', live: true, activity: { kind: 'waiting_for_ai', text: "Waiting for the AI's reply.", why: 'tab_hidden' } });

  it('says so under the activity, in one sentence', async () => {
    const { app } = await started(snapshot({ history: [waiting()] }));
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(byTestId(target, 'live-tab-hidden').textContent).toBe("This chat's page is not on screen: its tab is in the background, or another window covers the browser. Show it so the site goes on.");
    expect(byTestId(target, 'live-activity').textContent).toBe("Waiting for the AI's reply.");
  });

  it('says nothing without the reason, or for a reason this version does not know', async () => {
    const plain = row({ task: T1, state: 'running', live: true, activity: { kind: 'waiting_for_ai', text: 'Waiting.' } });
    const odd = row({ task: T1, state: 'running', live: true, activity: { kind: 'waiting_for_ai', text: 'Waiting.', why: 'something_new' } });
    const { app } = await started(snapshot({ history: [plain] }));
    for (const r of [plain, odd]) {
      const { target } = render(LiveLine, { app, row: r });
      expect(target.querySelector('[data-testid="live-tab-hidden"]')).toBeNull();
    }
  });

  it('is the same sentence on Status and in the task detail, from one table', async () => {
    const { app } = await started(snapshot({ history: [waiting()] }));
    const a = render(StatusScreen, { app, go: () => undefined });
    await settle();
    expect(byTestId(a.target, 'live-tab-hidden').textContent).toBe(TAB_HIDDEN_WORDS);
    const b = render(TaskDetail, { app, row: app.history[0] as HistoryRow });
    expect(byTestId(b.target, 'live-tab-hidden').textContent).toBe(TAB_HIDDEN_WORDS);
    // One definition: no screen or component writes the sentence itself.
    for (const f of ['lib/components/LiveLine.svelte', 'screens/StatusScreen.svelte', 'screens/LiveChat.svelte', 'screens/TaskDetail.svelte', 'screens/SitesScreen.svelte']) {
      expect(readFileSync(path.join(SRC, f), 'utf8')).not.toContain('in the background');
    }
  });
});

describe('The site mode on Status', () => {
  it('Chat or Task is shown next to the chat of a running task, and nothing for a site without modes', async () => {
    const live = row({ task: T1, state: 'running', live: true, tab: 2, chat: chatLabel({ site: 'gemini', site_name: 'Gemini' }), activity: { kind: 'running', text: 'Running.' } });
    const other = row({ task: 't00000000000000b2', state: 'running', live: true, tab: 1, chat: chatLabel({ chat: 'chat9', site: 'grok', site_name: 'Grok' }), activity: { kind: 'running', text: 'Running.' } });
    const { app, backend } = await started(snapshot({ history: [live, other] }));
    backend.sitesOverview.mockResolvedValue(view({ chats: [chat({ tab: 1, chat: chatLabel({ site: 'grok' }) }), chat({ tab: 2, chat: chatLabel({ site: 'gemini' }), mode: 'task' })] }));
    const { target } = render(StatusScreen, { app, go: () => undefined });
    await settle();
    const groups = allByTestId(target, 'live-chat');
    expect(groups).toHaveLength(2);
    const modes = groups.map((g) => g.querySelector('[data-testid="chat-mode"]')?.textContent ?? null);
    expect(modes.filter((m) => m !== null)).toEqual(['Task']);
  });
});

describe('Settings: let agents switch Gemini between Chat and Task', () => {
  it('is a checkbox in the control server group, on by default, with its words', async () => {
    const { app } = await started(snapshot({ control: { enabled: true, allow_send: false, allow_mode_switch: true, endpoint: { url: 'http://127.0.0.1:50321/mcp', token: 'x' } } }));
    const { target } = render(SettingsScreen, { app });
    const box = byTestId<HTMLInputElement>(target, 'control-mode-switch');
    expect(box.checked).toBe(true);
    expect(box.closest('fieldset')?.getAttribute('data-testid')).toBe('control-settings');
    expect(box.closest('label')?.textContent).toContain(CONTROL_MODE_WORDS.label);
    expect(text(byTestId(target, 'control-mode-switch-help'))).toBe(CONTROL_MODE_WORDS.help);
  });

  it('turning it off sends the whole setting with the other choices kept, and it is only meaningful while the server runs', async () => {
    const { app, backend } = await started(snapshot({ control: { enabled: true, allow_send: true, allow_mode_switch: true, endpoint: { url: 'http://127.0.0.1:50321/mcp', token: 'x' } } }));
    const { target } = render(SettingsScreen, { app });
    click(byTestId(target, 'control-mode-switch'));
    await settle();
    expect(backend.setControlSettings).toHaveBeenLastCalledWith({ enabled: true, allow_send: true, allow_mode_switch: false });
    expect(app.control?.allow_mode_switch).toBe(false);
    expect(byTestId<HTMLInputElement>(target, 'control-mode-switch').checked).toBe(false);
    // Another change keeps it off.
    click(byTestId(target, 'control-send'));
    await settle();
    expect(backend.setControlSettings).toHaveBeenLastCalledWith({ enabled: true, allow_send: false, allow_mode_switch: false });
  });

  it('is disabled while the control server is off', async () => {
    const { app } = await started();
    const { target } = render(SettingsScreen, { app });
    expect(byTestId<HTMLInputElement>(target, 'control-mode-switch').disabled).toBe(true);
  });
});
