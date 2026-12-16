// The files and folders the AI watches (fs.watch): listed on Processes with
// their chat, ended by the user's Stop, and taken from the snapshot.
import { describe, expect, it } from 'vitest';
import ProcessesScreen from '../../src/screens/ProcessesScreen.svelte';
import { HOSTILE, allByTestId, byTestId, chatLabel, click, injected, render, settle, snapshot, started } from './helpers.ts';
import type { WatchInfo } from '../../src/lib/types.ts';

function watch(over: Partial<WatchInfo> = {}): WatchInfo {
  return {
    id: 'w1',
    chat: chatLabel({ chat: 'chat2', site: 'gemini', site_name: 'Gemini', title: 'Plan the release' }),
    path: 'C:/Users/name/project',
    recursive: true,
    entries: 1204,
    waiting: 3,
    age_secs: 40,
    ends_in_secs: 560,
    ...over,
  };
}

describe('Watched files and folders', () => {
  it('lists each watch with its chat, its size and when it ends', async () => {
    const { app } = await started(snapshot({ watches: [watch(), watch({ id: 'w2', recursive: false, entries: 1, path: 'C:/Users/name/a.txt' })] }));
    const { target } = render(ProcessesScreen, { app });
    await settle();
    const rows = allByTestId(target, 'watch-row');
    expect(rows).toHaveLength(2);
    expect(rows[0]?.textContent).toContain('with everything below it');
    expect(rows[0]?.textContent).toContain('1,204 entries');
    expect(rows[0]?.textContent).toContain('3 waiting to be read');
    expect(rows[0]?.textContent).toContain('9 min 20 s');
    expect(rows[1]?.textContent).toContain('this level only');
    expect(rows[1]?.textContent).toContain('1 entry');
    expect(allByTestId(target, 'watch-chat')[0]?.textContent).toBe('Gemini: Plan the release');
  });

  it('shows nothing when no file is watched, and none from an app that sends no list', async () => {
    const { app } = await started();
    const { target } = render(ProcessesScreen, { app });
    await settle();
    expect(app.watches).toEqual([]);
    expect(target.querySelector('[data-testid="watch-list"]')).toBeNull();
  });

  it('shows the AI-written chat title and path as text only', async () => {
    const { app } = await started(
      snapshot({ watches: [watch({ chat: chatLabel({ site_name: HOSTILE.script, title: HOSTILE.html }), path: HOSTILE.rtl })] }),
    );
    const { target } = render(ProcessesScreen, { app });
    await settle();
    expect(injected(target)).toEqual([]);
  });

  it('stops a watch from the app and reads the list again', async () => {
    const { app, backend } = await started(snapshot({ watches: [watch()] }));
    backend.watches.mockResolvedValue([]);
    const { target } = render(ProcessesScreen, { app });
    await settle();
    click(byTestId(target, 'watch-stop'));
    await settle();
    expect(backend.stopWatch).toHaveBeenCalledWith('w1');
    expect(app.watches).toEqual([]);
    expect(target.querySelector('[data-testid="watch-list"]')).toBeNull();
  });

  it('says so when a watch cannot be stopped', async () => {
    const { app, backend } = await started(snapshot({ watches: [watch()] }));
    backend.stopWatch.mockRejectedValueOnce({ code: 'refused', message: 'No watch w1.' });
    const { target } = render(ProcessesScreen, { app });
    await settle();
    click(byTestId(target, 'watch-stop'));
    await settle();
    expect(byTestId(target, 'watch-error').textContent).toContain('No watch w1.');
  });
});
