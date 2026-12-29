// Home: the headline and the next step while something is missing, and what
// is shown of the chats that work now.
import { flushSync } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import type { Snapshot, StatusView } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, chatLabel, click, render, row, scope, settle, snapshot, started, status } from './helpers.ts';

const T1 = 't0000000000000001';
const T2 = 't0000000000000002';
const ORIGIN = 'chrome-extension://abcdefghijklmnopabcdefghijklmnop';
const client = { browser: 'Brave', browser_version: '147', platform: 'Windows' };

async function screen(over: Partial<Snapshot> = {}) {
  const s = await started(snapshot(over));
  const go = vi.fn();
  const shown = render(StatusScreen, { app: s.app, go });
  await settle();
  return { ...s, ...shown, go };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
const headline = (t: ParentNode): string => byTestId(t, 'status-headline').textContent;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

const away = (over: Partial<StatusView> = {}): StatusView => status({ connected: false, paired_origin: ORIGIN, ...over });

describe('While Galamay starts', () => {
  it('says so, and offers no step', async () => {
    const { app, target } = await screen();
    app.status = null;
    flushSync();
    expect(headline(target)).toBe('Galamay is starting.');
    expect(target.textContent).toContain('This takes a moment.');
    expect(target.querySelector('ol.steps')).toBeNull();
    expect(absent(target, 'connection-details')).toBe(true);
  });
});

describe('While the browser is away', () => {
  it.each([
    [{}, 'Open the browser with the Galamay extension.'],
    [{ other_browser: 'firefox' as const }, 'Firefox tried to connect, but Galamay works with one browser at a time and is paired with another one.'],
    [{ other_browser: 'chromium' as const }, 'A Chrome, Edge or Brave browser tried to connect, but Galamay works with one browser at a time and is paired with another one.'],
    [{ other_browser: 'chromium' as const, paired: { origin: ORIGIN, paired_at: 0, client } }, 'is paired with Brave.'],
  ])('says what to do, naming the paired browser only when it is known (%#)', async (over, words) => {
    const { target } = await screen({ status: away(over) });
    expect(target.textContent).toContain(words);
    expect(headline(target)).toContain('not connected');
  });

  it('counts the folders already granted among the steps done', async () => {
    const { target } = await screen({ status: away(), scopes: [scope(), scope({ path: 'C:/Users/me/Docs' })] });
    expect(target.querySelector('ol.steps')?.textContent).toContain('Done. 2 folders granted.');
    expect(target.querySelector('ol.steps')?.textContent).toContain('connects by itself');
  });

  it('leads to the folders when none is granted', async () => {
    const { target, go } = await screen({ status: status() });
    await press(buttonByText(target, 'Go to folders'));
    expect(go).toHaveBeenCalledWith('folders');
  });
});

describe('The connection details', () => {
  it('name the pairing, or the browser it is in, and the version of the extension', async () => {
    const named = await screen({ status: status({ paired: { origin: ORIGIN, paired_at: 0, name: 'Laptop', client } }) });
    const details = byTestId(named.target, 'connection-details');
    expect(byTestId(details, 'status-paired-with').textContent).toContain('Laptop');
    expect(details.textContent).toContain('Brave');
    expect(details.textContent.replace(/\s+/g, ' ')).toContain('version 1.0.0');
    document.body.replaceChildren();

    const nameless = await screen({ status: status({ paired: { origin: ORIGIN, paired_at: 0, name: 'Laptop' }, ext_version: null }) });
    expect(byTestId(nameless.target, 'connection-details').textContent).not.toContain('version');
    document.body.replaceChildren();

    const browser = await screen({ status: status({ paired: { origin: ORIGIN, paired_at: 0, client } }) });
    expect(byTestId(browser.target, 'status-paired-with').textContent).toContain('Paired with the extension in Brave');
  });
});

describe('News', () => {
  it('of a new release leads to About', async () => {
    const { app, target, go } = await screen();
    app.update = { state: 'available', version: '9.9.0', notes: '', by_hand: false };
    flushSync();
    expect(byTestId(target, 'update-note').textContent.replace(/\s+/g, ' ')).toContain('Galamay 9.9.0 is out.');
    await press(buttonByText(byTestId(target, 'update-note'), 'See what is new'));
    expect(go).toHaveBeenCalledWith('about');
  });

  it('can be dismissed one notice at a time', async () => {
    const { target } = await screen({ warnings: ['First warning.', 'Second warning.'] });
    expect(byTestId(target, 'notices').querySelectorAll('li')).toHaveLength(2);
    await press(buttonByText(byTestId(target, 'notices'), 'Dismiss'));
    expect(byTestId(target, 'notices').textContent).not.toContain('First warning.');
    expect(byTestId(target, 'notices').textContent).toContain('Second warning.');
  });
});

describe('Tasks', () => {
  it('that run show the model and mode of their chat, and say when they could not be stopped', async () => {
    const history = [row({ task: T1, goal: '', live: true, state: 'running', chat: chatLabel({ model: 'Old model' }), tab: 3 })];
    const { app, backend, target } = await screen({ history, scopes: [scope()] });
    expect(byTestId(target, 'live-task').textContent).toContain('No request was recorded');
    // With no tab known, the task's own record is shown.
    expect(byTestId(target, 'chat-model').textContent).toBe('Model: Old model');
    expect(absent(target, 'chat-mode')).toBe(true);
    app.sites = { sites: [], probes: [], chats: [{ tab: 3, chat: chatLabel({ model: 'New model' }), state: 'ready', present: true, hidden: false, mode: 'task', task_live: true }] };
    flushSync();
    expect(byTestId(target, 'chat-model').textContent).toBe('Model: New model');
    expect(byTestId(target, 'chat-mode').textContent).not.toBe('');

    backend.stopTask.mockRejectedValueOnce({ code: 'failed', message: 'It could not be stopped.' });
    await press(buttonByText(target, 'Stop this task'));
    expect(target.textContent).toContain('It could not be stopped.');
    await press(buttonByText(target.querySelector('[role=alert]') as HTMLElement, 'Dismiss'));
    expect(target.textContent).not.toContain('It could not be stopped.');
    await press(buttonByText(target, 'Stop this task'));
    expect(backend.stopTask).toHaveBeenLastCalledWith(T1);
    expect(target.querySelector('[role=alert]')).toBeNull();
  });

  it('that ended lead to History', async () => {
    const { target, go } = await screen({ history: [row({ task: T2, goal: '' })], scopes: [scope()] });
    const late = byTestId(target, 'lately').querySelector('button') as HTMLElement;
    expect(late.textContent).toContain('No request was recorded');
    await press(late);
    expect(go).toHaveBeenCalledWith('history');
  });
});

describe('The first run', () => {
  it('leads to a chat and to Help', async () => {
    const { target, go } = await screen({ scopes: [scope()] });
    expect(allByTestId(target, 'try-it')).toHaveLength(1);
    await press(buttonByText(byTestId(target, 'try-it'), 'Open a chat'));
    expect(go).toHaveBeenLastCalledWith('pairing');
    await press(byTestId(target, 'how-to'));
    expect(go).toHaveBeenLastCalledWith('help');
  });
});
