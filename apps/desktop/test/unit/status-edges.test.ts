// Home: what is shown when less is known than usual, and of the chats that
// work now.
import { flushSync } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import type { Snapshot } from '../../src/lib/types.ts';
import { buttonByText, byTestId, chatLabel, click, render, row, scope, settle, snapshot, started } from './helpers.ts';

const T1 = 't0000000000000001';

async function screen(over: Partial<Snapshot> = {}) {
  const s = await started(snapshot(over));
  const shown = render(StatusScreen, { app: s.app, go: vi.fn() });
  await settle();
  return { ...s, ...shown };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
const headline = (t: ParentNode): string => byTestId(t, 'status-headline').textContent;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

describe('While Galamay starts', () => {
  it('says so, and offers no step', async () => {
    const { app, target } = await screen();
    app.status = null;
    flushSync();
    expect(headline(target)).toBe('Galamay is starting.');
    expect(target.textContent).toContain('This takes a moment.');
    expect(target.querySelector('[data-testid="setup"], [data-testid="home-sites"], [data-testid="home-browser"]')).toBeNull();
  });
});

describe('News', () => {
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
    expect(byTestId(target, 'chat-model').textContent).toBe('Old model');
    expect(absent(target, 'chat-mode')).toBe(true);
    app.sites = { sites: [], probes: [], chats: [{ tab: 3, chat: chatLabel({ model: 'New model' }), state: 'ready', present: true, hidden: false, mode: 'task', task_live: true }] };
    flushSync();
    expect(byTestId(target, 'chat-model').textContent).toBe('New model');
    expect(byTestId(target, 'chat-mode').textContent).not.toBe('');

    backend.stopTask.mockRejectedValueOnce({ code: 'failed', message: 'It could not be stopped.' });
    await press(byTestId(target, 'live-stop'));
    expect(target.textContent).toContain('It could not be stopped.');
    await press(buttonByText(target.querySelector('[role=alert]') as HTMLElement, 'Dismiss'));
    expect(target.textContent).not.toContain('It could not be stopped.');
    await press(byTestId(target, 'live-stop'));
    expect(backend.stopTask).toHaveBeenLastCalledWith(T1);
    expect(target.querySelector('[role=alert]')).toBeNull();
  });
});

