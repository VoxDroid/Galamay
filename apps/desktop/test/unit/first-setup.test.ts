// The shell's side of the window: what a new copy set up by itself, the click
// on a notification about a task, and the words for them.
import { flushSync } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { nativeWords } from '../../src/lib/language.ts';
import { AppState } from '../../src/lib/state.svelte.ts';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import { byTestId, click, fakeBackend, render, scope, settle, snapshot } from './helpers.ts';

const DONE = { folder: '/home/me/Galamay', starts_with_computer: true };

async function started(snap = snapshot()) {
  const backend = fakeBackend(snap);
  const app = new AppState(backend);
  await app.start();
  flushSync();
  return { app, backend };
}

describe('what a new copy set up by itself', () => {
  it('is kept until it is dismissed', async () => {
    const { app, backend } = await started(snapshot({ first_setup: DONE }));
    expect(app.firstSetup).toEqual(DONE);
    await app.dismissFirstSetup();
    expect(app.firstSetup).toBeNull();
    expect(backend.dismissFirstSetup).toHaveBeenCalledOnce();
  });

  it('goes away here also when the app cannot be told', async () => {
    const { app, backend } = await started(snapshot({ first_setup: DONE }));
    backend.dismissFirstSetup.mockRejectedValueOnce(new Error('no'));
    await app.dismissFirstSetup();
    expect(app.firstSetup).toBeNull();
    expect(app.notices).toEqual([]);
  });

  it('arrives with the snapshot the app asks to have read again', async () => {
    const { app, backend } = await started();
    expect(app.firstSetup).toBeNull();
    backend.snapshot.mockResolvedValue(snapshot({ first_setup: DONE }));
    backend.emit({ kind: 'resync' });
    await expect.poll(() => app.firstSetup).toEqual(DONE);
  });
});

describe('a click on the notification about a task', () => {
  it('opens Home, unless the question about closing is open', async () => {
    const { app, backend } = await started();
    app.screen = 'history';
    backend.emit({ kind: 'show_home' });
    expect(app.screen).toBe('status');
    app.screen = 'history';
    backend.emit({ kind: 'close_requested' });
    backend.emit({ kind: 'show_home' });
    expect(app.screen).toBe('history');
  });
});

describe('the words about tasks for the notifications', () => {
  it('name no task and no file', () => {
    const w = nativeWords();
    expect([w.finished, w.stopped_early, w.paused]).toEqual([
      'The AI finished a task.',
      'A task of the AI stopped early.',
      'A task of the AI is paused. Open Galamay to see why.',
    ]);
  });
});

describe('Home says what was set up by itself', () => {
  async function home(over = {}) {
    const { app, backend } = await started(snapshot({ first_setup: DONE, start_at_login: true, scopes: [scope({ path: DONE.folder })], ...over }));
    const go = vi.fn();
    const { target } = render(StatusScreen, { app, go });
    await settle();
    return { app, backend, target, go, note: (): Element | null => target.querySelector('[data-testid="first-setup"]') };
  }

  it('names the folder and leads to the others', async () => {
    const { target, go, note } = await home();
    expect(note()?.textContent).toContain('Galamay');
    click(byTestId(target, 'first-folder'));
    expect(go).toHaveBeenCalledWith('folders');
  });

  it('turns the start with the computer off from there, and that line goes', async () => {
    const { app, backend, target, note } = await home();
    backend.setStartAtLogin.mockRejectedValueOnce({ code: 'failed', message: 'It could not be changed.' });
    click(byTestId(target, 'first-start-off'));
    await settle();
    expect(byTestId(target, 'first-setup-error').textContent).toContain('It could not be changed.');
    click(byTestId(target, 'first-setup-error').querySelector('button') as HTMLElement);
    flushSync();
    expect(target.querySelector('[data-testid="first-setup-error"]')).toBeNull();
    backend.setStartAtLogin.mockResolvedValueOnce(false);
    click(byTestId(target, 'first-start-off'));
    await settle();
    expect(app.startAtLogin).toBe(false);
    expect(target.querySelector('[data-testid="first-start-off"]')).toBeNull();
    expect(note()).not.toBeNull();
  });

  it('goes once it was seen', async () => {
    const { backend, target, note } = await home();
    click(byTestId(target, 'first-seen'));
    await settle();
    expect(note()).toBeNull();
    expect(backend.dismissFirstSetup).toHaveBeenCalledOnce();
  });

  it('is not there where all of it was changed since, or only the folder was', async () => {
    expect((await home({ start_at_login: false, scopes: [scope()] })).note()).toBeNull();
    const rest = await home({ scopes: [scope()] });
    expect(rest.target.querySelector('[data-testid="first-folder"]')).toBeNull();
    expect(rest.target.querySelector('[data-testid="first-start-off"]')).not.toBeNull();
  });
});
