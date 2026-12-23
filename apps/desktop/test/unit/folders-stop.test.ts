// Granted folders: processes that could not be stopped when commands are
// turned off, and a removal that is still being asked about.
import { describe, expect, it } from 'vitest';
import FoldersScreen from '../../src/screens/FoldersScreen.svelte';
import { buttonByText, byTestId, click, proc, render, scope, settle, snapshot, started } from './helpers.ts';

const DIR = 'C:/Users/me/Projects';
const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

async function turnOffAndStop() {
  const s = await started(snapshot({ scopes: [scope({ path: DIR, access: 'read_write', commands: true })], processes: [proc({ cwd: DIR })] }));
  s.backend.stopProcess.mockRejectedValue({ code: 'failed', message: 'The process would not stop.' });
  const { target } = render(FoldersScreen, { app: s.app });
  await press(byTestId(target, 'commands-switch'));
  await press(byTestId(target, 'commands-off-confirm-yes'));
  return { ...s, target };
}

describe('A process that could not be stopped when commands are turned off', () => {
  it('is said', async () => {
    const { target, backend } = await turnOffAndStop();
    expect(backend.stopProcess).toHaveBeenCalledWith('p1');
    expect(byTestId(target, 'folders-error').textContent).toContain('The process would not stop.');
    expect(absent(target, 'folders-note')).toBe(true);
  });
  it('is not called stopped once the failure is put away', async () => {
    const { target } = await turnOffAndStop();
    await press(buttonByText(byTestId(target, 'folders-error'), 'Dismiss'));
    expect(target.querySelector('[data-testid="folders-note"]')?.textContent ?? '').not.toContain('its processes were stopped');
  });
});

describe('The question before a folder is removed', () => {
  it('says what removing it changes, or nothing more when the engine has no words for it', async () => {
    const s = await started(snapshot({ scopes: [scope({ path: DIR })] }));
    s.backend.folderRemoval.mockResolvedValue({ changes: [], message: 'Two running processes are stopped.' });
    const { target } = render(FoldersScreen, { app: s.app });
    await press(byTestId(target, 'remove-folder'));
    expect(byTestId(target, 'remove-preview').textContent).toBe('Two running processes are stopped.');
    await press(buttonByText(byTestId(target, 'remove-confirm'), 'Cancel'));
    s.backend.folderRemoval.mockResolvedValue({ changes: [] } as never);
    await press(byTestId(target, 'remove-folder'));
    expect(byTestId(target, 'remove-preview').textContent).toBe('');
    expect(s.backend.removeFolder).not.toHaveBeenCalled();
  });
});
