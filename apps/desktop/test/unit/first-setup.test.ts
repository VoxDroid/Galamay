// The shell's side of the window: what a new copy set up by itself, the click
// on a notification about a task, and the words for them.
import { flushSync } from 'svelte';
import { describe, expect, it } from 'vitest';
import { nativeWords } from '../../src/lib/language.ts';
import { AppState } from '../../src/lib/state.svelte.ts';
import { fakeBackend, snapshot } from './helpers.ts';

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
