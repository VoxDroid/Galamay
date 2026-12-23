// Granted folders when something does not go to plan: the system picker, a
// refusal from the engine, and the questions that are answered with no.
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import FoldersScreen from '../../src/screens/FoldersScreen.svelte';
import type { Snapshot } from '../../src/lib/types.ts';
import { buttonByText, byTestId, click, proc, render, scope, settle, snapshot, started } from './helpers.ts';

const DIR = 'C:/Users/me/Projects';
const refused = { code: 'refused', message: 'That was refused.' };

async function screen(over: Partial<Snapshot> = {}) {
  const s = await started(snapshot(over));
  return { ...s, ...render(FoldersScreen, { app: s.app }) };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

function type(el: HTMLInputElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

const choose = (t: ParentNode, access: 'read' | 'read_write'): void => {
  byTestId(t, 'grant-panel').querySelector<HTMLInputElement>(`input[value=${access}]`)?.click();
  flushSync();
};

/** Shows the failure by its words, then closes it. */
function closeFailure(t: ParentNode, words = refused.message): void {
  expect(byTestId(t, 'folders-error').textContent).toContain(words);
  click(buttonByText(byTestId(t, 'folders-error'), 'Dismiss'));
  expect(absent(t, 'folders-error')).toBe(true);
}

afterEach(() => {
  vi.useRealTimers();
});

describe('Granting a folder', () => {
  it('takes the picked folder to the panel, and grants nothing by itself', async () => {
    const { backend, target } = await screen();
    backend.pickFolder.mockResolvedValueOnce(DIR);
    await press(byTestId(target, 'pick-folder'));
    expect(byTestId(target, 'grant-panel').textContent).toContain('Projects');
    expect(backend.addFolder).not.toHaveBeenCalled();
    await press(byTestId(target, 'grant-cancel'));
    expect(absent(target, 'grant-panel')).toBe(true);
    expect(document.activeElement).toBe(byTestId(target, 'pick-folder'));
  });

  it('opens one picker at a time, and stays quiet when it is closed or already open', async () => {
    const { backend, target } = await screen();
    let answer: (path: string | null) => void = () => {};
    backend.pickFolder.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
    const button = byTestId<HTMLButtonElement>(target, 'pick-folder');
    // Two presses land before the button is drawn disabled.
    button.click();
    button.click();
    expect(backend.pickFolder).toHaveBeenCalledTimes(1);
    answer(null);
    await settle();
    expect(absent(target, 'grant-panel')).toBe(true);
    expect(absent(target, 'folders-error')).toBe(true);
    expect(button.disabled).toBe(false);

    backend.pickFolder.mockRejectedValueOnce({ code: 'busy', message: 'A folder dialog is already open.' });
    await press(button);
    expect(absent(target, 'folders-error')).toBe(true);
    backend.pickFolder.mockRejectedValueOnce({ code: 'failed', message: 'The folder dialog could not be opened.' });
    await press(button);
    closeFailure(target, 'The folder dialog could not be opened.');
  });

  it('grants read and write when that is chosen, says so and empties the field', async () => {
    const { backend, target } = await screen();
    type(byTestId<HTMLInputElement>(target, 'typed-path'), DIR);
    await press(byTestId(target, 'typed-next'));
    choose(target, 'read_write');
    expect(byTestId(target, 'grant').textContent).toBe('Grant read and write');
    await press(byTestId(target, 'grant'));
    expect(backend.addFolder).toHaveBeenCalledWith(DIR, 'read_write');
    expect(byTestId(target, 'folders-note').textContent).toContain('Folder granted, read and write.');
    expect(byTestId<HTMLInputElement>(target, 'typed-path').value).toBe('');
    click(buttonByText(byTestId(target, 'folders-note'), 'Dismiss'));
    expect(absent(target, 'folders-note')).toBe(true);
  });

  it('says it was granted read only', async () => {
    const { target } = await screen();
    type(byTestId<HTMLInputElement>(target, 'typed-path'), DIR);
    await press(byTestId(target, 'typed-next'));
    choose(target, 'read');
    await press(byTestId(target, 'grant'));
    expect(byTestId(target, 'folders-note').textContent).toContain('Folder granted, read only.');
  });

  it('grants nothing when Grant is pressed just after Cancel', async () => {
    const { backend, target } = await screen();
    type(byTestId<HTMLInputElement>(target, 'typed-path'), DIR);
    await press(byTestId(target, 'typed-next'));
    choose(target, 'read_write');
    const grant = byTestId<HTMLButtonElement>(target, 'grant');
    byTestId<HTMLButtonElement>(target, 'grant-cancel').click();
    grant.click();
    await settle();
    expect(backend.addFolder).not.toHaveBeenCalled();
  });

  it('closes the panel with Escape only from inside it, and not while the grant runs', async () => {
    const { app, target } = await screen();
    const escape = (el: EventTarget, key = 'Escape'): void => {
      el.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
      flushSync();
    };
    escape(document.body);
    type(byTestId<HTMLInputElement>(target, 'typed-path'), DIR);
    await press(byTestId(target, 'typed-next'));
    const radio = byTestId(target, 'grant-panel').querySelector('input[type=radio]') as HTMLInputElement;
    escape(document.body);
    escape(window);
    escape(radio, 'Enter');
    app.busy.add('folders');
    escape(radio);
    expect(absent(target, 'grant-panel')).toBe(false);
    app.busy.delete('folders');
    escape(radio);
    expect(absent(target, 'grant-panel')).toBe(true);
  });
});

describe('A granted folder', () => {
  const rw = scope({ path: DIR, access: 'read_write' });

  it('is made read only at once, and says so or why not', async () => {
    const { backend, target } = await screen({ scopes: [rw] });
    backend.setFolderAccess.mockRejectedValueOnce(refused);
    await press(buttonByText(target, 'Make read only'));
    closeFailure(target);
    expect(absent(target, 'folders-note')).toBe(true);
    await press(buttonByText(target, 'Make read only'));
    expect(backend.setFolderAccess).toHaveBeenLastCalledWith(DIR, 'read');
    expect(byTestId(target, 'folders-note').textContent).toContain('Changed to read only.');
  });

  it('says so once changes are allowed', async () => {
    const { target } = await screen({ scopes: [scope({ path: DIR })] });
    await press(byTestId(target, 'allow-changes'));
    await press(buttonByText(target, 'Change to read and write'));
    expect(byTestId(target, 'folders-note').textContent).toContain('Changed to read and write.');
  });

  it('is not asked about when what its removal changes could not be read, and stays when removing is refused', async () => {
    const { backend, target } = await screen({ scopes: [scope({ path: DIR })] });
    backend.folderRemoval.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'remove-folder'));
    expect(absent(target, 'remove-confirm')).toBe(true);
    closeFailure(target);
    await press(byTestId(target, 'remove-folder'));
    backend.removeFolder.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'remove-confirm-yes'));
    expect(absent(target, 'remove-confirm')).toBe(true);
    expect(absent(target, 'folders-note')).toBe(true);
    closeFailure(target);
  });

  it('keeps commands off when the question is cancelled, and says why they could not be turned on', async () => {
    const { backend, target } = await screen({ scopes: [rw] });
    const box = (): HTMLInputElement => byTestId<HTMLInputElement>(target, 'commands-switch');
    await press(box());
    await press(buttonByText(byTestId(target, 'commands-on-confirm'), 'Cancel'));
    expect(backend.setCommands).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(box());
    await press(box());
    backend.setCommands.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'commands-on-confirm-yes'));
    expect(box().checked).toBe(false);
    expect(absent(target, 'folders-note')).toBe(true);
    closeFailure(target);
    await press(box());
    await press(byTestId(target, 'commands-on-confirm-yes'));
    expect(byTestId(target, 'folders-note').textContent).toContain('Each command still asks you first');
  });

  it('leaves the processes running when that is chosen, or changes nothing on Cancel', async () => {
    const running = proc({ cwd: `${DIR}/site` });
    const { backend, target } = await screen({ scopes: [{ ...rw, commands: true }], processes: [running, proc({ id: 'p2', cwd: DIR })] });
    const box = (): HTMLInputElement => byTestId<HTMLInputElement>(target, 'commands-switch');
    await press(box());
    expect(byTestId(target, 'commands-off-running').textContent).toContain('2 processes');
    await press(buttonByText(byTestId(target, 'commands-off-confirm'), 'Cancel'));
    expect(backend.setCommands).not.toHaveBeenCalled();
    expect(box().checked).toBe(true);
    expect(document.activeElement).toBe(box());
    await press(box());
    await press(byTestId(target, 'commands-off-confirm-other'));
    expect(backend.setCommands).toHaveBeenCalledWith(DIR, false);
    expect(backend.stopProcess).not.toHaveBeenCalled();
    expect(byTestId(target, 'folders-note').textContent).toContain('Processes already running go on');
  });

  it('says when a process could not be stopped, not that all were', async () => {
    const { backend, target } = await screen({ scopes: [{ ...rw, commands: true }], processes: [proc({ cwd: DIR })] });
    await press(byTestId(target, 'commands-switch'));
    backend.stopProcess.mockRejectedValueOnce({ code: 'failed', message: 'It could not be stopped.' });
    await press(byTestId(target, 'commands-off-confirm-yes'));
    expect(absent(target, 'folders-note')).toBe(true);
    closeFailure(target, 'It could not be stopped.');
  });

  it('says the processes were stopped', async () => {
    const { target } = await screen({ scopes: [{ ...rw, commands: true }], processes: [proc({ cwd: DIR })] });
    await press(byTestId(target, 'commands-switch'));
    await press(byTestId(target, 'commands-off-confirm-yes'));
    expect(byTestId(target, 'folders-note').textContent).toContain('its processes were stopped');
  });

  it('is looked at again while the screen is open, and no longer after it is left', async () => {
    vi.useFakeTimers();
    const { backend, destroy } = await screen();
    const reads = (): number => backend.scopes.mock.calls.length;
    await vi.advanceTimersByTimeAsync(1000);
    const first = reads();
    await vi.advanceTimersByTimeAsync(4000);
    expect(reads()).toBe(first + 1);
    destroy();
    await vi.advanceTimersByTimeAsync(12_000);
    expect(reads()).toBe(first + 1);
  });
});
