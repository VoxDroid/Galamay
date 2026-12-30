/**
 * The newer extension in the app's folder, through the background worker
 * (test/unit/worker-world.ts).
 */
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { APP_COPY_KEY, FROM_APP } from '../../src/background/app-copy.ts';
import { app, endWorker, openChat, openPanel, pass, resetWorld, running, snapshot, startWorker, told, until, world } from './worker-world.ts';

beforeEach(() => {
  vi.useFakeTimers();
  resetWorld();
  world.appCopyVersion = '1.0.0';
  world.installType = 'development';
  world.versionName = `0.0.0${FROM_APP}`;
});
afterEach(() => {
  endWorker();
  vi.restoreAllMocks();
  vi.useRealTimers();
});
afterAll(() => vi.unstubAllGlobals());

describe('the app has a newer extension in its folder', () => {
  it('loads it once the app has named its tasks and none goes on', async () => {
    world.restated = [running(1, 'task1')];
    await startWorker();
    await pass(200);
    expect(world.reloads).toBe(0);
    app({ type: 'task_state', tab: 1, task: 'task1', state: 'done' });
    await pass(200);
    expect(world.reloads).toBe(1);
    expect(world.local.get(APP_COPY_KEY)).toEqual({ reloadedFor: '1.0.0' });
  });

  it('waits for an app that has not named them yet', async () => {
    world.restated = null;
    await startWorker();
    await pass(200);
    expect(world.reloads).toBe(0);
    app({ type: 'synced', tasks: 0 });
    await pass(200);
    expect(world.reloads).toBe(1);
  });

  it('tells a downloaded copy once, in the side panel', async () => {
    world.versionName = undefined;
    await startWorker();
    const side = await openPanel();
    expect(snapshot(side)['update']).toBe('load_app_folder');
    side.say({ k: 'update_note_seen' });
    await pass(200);
    expect(snapshot(side)['update']).toBeUndefined();
    expect(world.reloads).toBe(0);
    expect(world.local.get(APP_COPY_KEY)).toEqual({ told: true });
  });

  it('waits for a message that is on its way into a chat', async () => {
    world.restated = [running(1, 'task1')];
    await startWorker();
    const chat = await openChat(1);
    app({ type: 'send_text', tab: 1, task: 'task1', seq: 1, text: '[galamay results]\nok' });
    await until(() => chat.of('send_text').length > 0, 'the message');
    app({ type: 'task_state', tab: 1, task: 'task1', state: 'done' });
    await pass(200);
    expect(world.reloads).toBe(0);
    const sent = chat.of('send_text')[0];
    chat.say({ k: 'delivery', rid: sent?.['rid'], key: sent?.['key'], ok: true });
    await pass(200);
    expect(world.reloads).toBe(1);
  });

  it('waits for the answer to an undo', async () => {
    world.restated = [running(1, 'task1')];
    await startWorker();
    const side = await openPanel();
    await openChat(1);
    app({ type: 'task_state', tab: 1, task: 'task1', state: 'done' });
    side.say({ k: 'undo', task: 'task1' });
    await pass(200);
    expect(told('undo')).toHaveLength(1);
    expect(world.reloads).toBe(0);
    app({ type: 'undo_report', re: told('undo')[0]?.['id'], task: 'task1', restored: 1, failed: [] });
    await pass(200);
    expect(world.reloads).toBe(1);
  });

  it('does not load again when the browser cannot keep that it did', async () => {
    world.localWriteFails = true;
    await startWorker();
    await pass(200);
    expect(world.reloads).toBe(0);
    expect(world.log.join('\n')).toContain('could not look for a newer extension');
  });
});
