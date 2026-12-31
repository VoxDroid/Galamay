// Folders: adding one at once, the three levels, a folder that is there
// already, a dropped one, and what goes wrong.
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import FoldersScreen from '../../src/screens/FoldersScreen.svelte';
import type { ScopeView, Snapshot } from '../../src/lib/types.ts';
import { HOSTILE, allByTestId, buttonByText, byTestId, click, injected, proc, render, scope, settle, snapshot, started } from './helpers.ts';

const DIR = 'C:/Users/me/Projects';
const refused = { code: 'refused', message: 'That was refused.' };
const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
const text = (el: Element | null | undefined): string => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

async function screen(over: Partial<Snapshot> = {}) {
  const s = await started(snapshot(over));
  const shown = render(FoldersScreen, { app: s.app });
  await settle();
  return { ...s, ...shown };
}

/** A backend that keeps its folders, as the app does. */
async function kept(first: ScopeView[] = [], over: Partial<Snapshot> = {}) {
  const s = await started(snapshot({ scopes: first, ...over }));
  let folders = first;
  const put = (path: string, change: Partial<ScopeView>): ScopeView => {
    const next = { ...(folders.find((f) => f.path === path) ?? scope({ path })), ...change };
    folders = [...folders.filter((f) => f.path !== path), next].sort((a, b) => a.path.localeCompare(b.path));
    return next;
  };
  s.backend.scopes.mockImplementation(() => Promise.resolve(folders));
  s.backend.addFolder.mockImplementation((path, access) => Promise.resolve(put(path, { access, commands: access === 'read_write' })));
  s.backend.setFolderAccess.mockImplementation((path, access, commands) => Promise.resolve(put(path, { access, commands: commands ?? access === 'read_write' })));
  s.backend.setCommands.mockImplementation((path, commands) => Promise.resolve(put(path, { commands })));
  const shown = render(FoldersScreen, { app: s.app });
  await settle();
  return { ...s, ...shown };
}

const level = (t: ParentNode, n = 0): HTMLSelectElement => t.querySelectorAll<HTMLSelectElement>('[data-testid="folder-level"]')[n] as HTMLSelectElement;

async function pickLevel(select: HTMLSelectElement, value: string): Promise<void> {
  await settle();
  select.value = value;
  select.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
}

async function typePath(t: HTMLElement, path: string): Promise<void> {
  if (absent(t, 'typed-path')) await press(byTestId(t, 'type-path'));
  const input = byTestId<HTMLInputElement>(t, 'typed-path');
  input.value = path;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  input.form?.requestSubmit();
  await settle();
}

function closeFailure(t: ParentNode, words = refused.message): void {
  expect(text(byTestId(t, 'folders-error'))).toContain(words);
  click(buttonByText(byTestId(t, 'folders-error'), 'Dismiss'));
  expect(absent(t, 'folders-error')).toBe(true);
}

afterEach(() => {
  vi.useRealTimers();
});

describe('Folders', () => {
  it('says one thing on top, keeps what stays blocked closed, and says when there is none', async () => {
    const { target } = await screen();
    expect(text(target.querySelector('.explain'))).toBe('Until you add one, the AI can see and change nothing here.');
    expect(byTestId<HTMLDetailsElement>(target, 'what-stays-blocked').open).toBe(false);
    expect(text(byTestId(target, 'what-stays-blocked'))).toContain('A command is not held back by this.');
    expect(text(byTestId(target, 'no-folders'))).toBe('No folder yet.');
  });

  it('adds a picked folder at once as Everything, and its row is the answer', async () => {
    const { backend, target } = await kept();
    backend.pickFolder.mockResolvedValueOnce(DIR);
    await press(byTestId(target, 'pick-folder'));
    expect(backend.addFolder).toHaveBeenCalledWith(DIR, 'read_write');
    expect(text(target.querySelector('.explain'))).toBe('The AI works in these folders. Commands can reach the whole computer.');
    expect(text(byTestId(target, 'folder-name'))).toBe('Projects');
    expect(level(target).value).toBe('everything');
    expect([...level(target).options].map((o) => o.value)).toEqual(['everything', 'files', 'look']);
    expect(document.activeElement).toBe(level(target));
    expect(text(byTestId(target, 'folder-added'))).toBe('Projects was added.');
    expect(absent(target, 'folders-note')).toBe(true);
    expect(absent(target, 'folder-here')).toBe(true);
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
    expect(absent(target, 'folders-error')).toBe(true);
    expect(backend.addFolder).not.toHaveBeenCalled();
    backend.pickFolder.mockRejectedValueOnce({ code: 'busy', message: 'A folder dialog is already open.' });
    await press(button);
    expect(absent(target, 'folders-error')).toBe(true);
    backend.pickFolder.mockRejectedValueOnce({ code: 'failed', message: 'The folder dialog could not be opened.' });
    await press(button);
    closeFailure(target, 'The folder dialog could not be opened.');
  });

  it('takes a typed path behind "Type a path", and keeps it when the engine refuses it', async () => {
    const { backend, target } = await screen();
    expect(absent(target, 'typed-path')).toBe(true);
    const open = byTestId(target, 'type-path');
    await press(open);
    expect(open.getAttribute('aria-expanded')).toBe('true');
    expect(document.activeElement).toBe(byTestId(target, 'typed-path'));
    await press(open);
    expect(absent(target, 'typed-path')).toBe(true);

    await typePath(target, '   ');
    expect(backend.addFolder).not.toHaveBeenCalled();
    closeFailure(target, 'Type the location of a folder first');
    backend.addFolder.mockRejectedValueOnce(refused);
    await typePath(target, DIR);
    closeFailure(target);
    expect(byTestId<HTMLInputElement>(target, 'typed-path').value).toBe(DIR);
    await typePath(target, `  ${DIR}  `);
    expect(backend.addFolder).toHaveBeenLastCalledWith(DIR, 'read_write');
    expect(absent(target, 'typed-path')).toBe(true);
  });

  it('says a folder that has a grant already is here, however it is spelled, and points at its row', async () => {
    const { backend, target } = await kept([scope({ path: DIR })]);
    // The app answers with the grant the folder has.
    backend.addFolder.mockResolvedValue(scope({ path: DIR }));
    backend.pickFolder.mockResolvedValueOnce('c:\\users\\me\\projects\\');
    await press(byTestId(target, 'pick-folder'));
    expect(backend.addFolder).toHaveBeenCalledWith('c:\\users\\me\\projects\\', 'read_write');
    expect(text(byTestId(target, 'folder-here'))).toBe('Already here.');
    expect(document.activeElement).toBe(level(target));
    expect(level(target).value).toBe('look');
    expect(text(byTestId(target, 'folder-added'))).toBe('');
  });

  it('shows why a folder made again under a listed path was not added', async () => {
    const { backend, target } = await kept([scope({ path: DIR })]);
    const stale = { code: 'refused', message: 'It is still listed. Remove that grant first, then grant this folder.' };
    backend.addFolder.mockRejectedValueOnce(stale);
    backend.pickFolder.mockResolvedValueOnce(DIR);
    await press(byTestId(target, 'pick-folder'));
    expect(absent(target, 'folder-here')).toBe(true);
    closeFailure(target, 'Remove that grant first');
  });

  it('lists a folder that was moved where it is now', async () => {
    const { backend, target } = await screen({ scopes: [scope({ path: DIR, exists: false })] });
    const moved = scope({ path: 'D:/Projects' });
    backend.addFolder.mockResolvedValueOnce(moved);
    backend.scopes.mockResolvedValue([moved]);
    backend.pickFolder.mockResolvedValueOnce('D:/Projects');
    await press(byTestId(target, 'pick-folder'));
    expect(backend.addFolder).toHaveBeenCalledWith('D:/Projects', 'read_write');
    expect(allByTestId(target, 'folder-row')).toHaveLength(1);
    expect(absent(target, 'folder-missing')).toBe(true);
    expect(text(byTestId(target, 'folder-added'))).toBe('Projects was added.');
  });
});

describe('A dropped folder', () => {
  async function drop(path: string, first: ScopeView[] = []) {
    const s = await kept(first);
    s.backend.emit({ kind: 'dropped', path });
    await settle();
    return s;
  }

  it('is asked about, with the focus on Not now', async () => {
    const { app, backend, target } = await drop(DIR);
    expect(app.screen).toBe('folders');
    expect(text(byTestId(byTestId(target, 'dropped'), 'path'))).toBe(DIR);
    expect(backend.addFolder).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(byTestId(target, 'dropped-not-now'));
    await press(byTestId(target, 'dropped-not-now'));
    expect(absent(target, 'dropped')).toBe(true);
    expect(app.droppedFolder).toBeNull();
    expect(document.activeElement).toBe(byTestId(target, 'pick-folder'));
  });

  it('is added when asked to', async () => {
    const { app, backend, target } = await drop(DIR);
    await press(byTestId(target, 'dropped-add'));
    expect(backend.addFolder).toHaveBeenCalledWith(DIR, 'read_write');
    expect(absent(target, 'dropped')).toBe(true);
    expect(app.droppedFolder).toBeNull();
    expect(level(target).value).toBe('everything');
  });

  it('is put away by Escape from inside its line only', async () => {
    const { target } = await drop(DIR);
    const escape = (el: EventTarget, key = 'Escape'): void => {
      el.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
      flushSync();
    };
    escape(document.body);
    escape(window);
    escape(byTestId(target, 'dropped-add'), 'Enter');
    expect(absent(target, 'dropped')).toBe(false);
    escape(byTestId(target, 'dropped-add'));
    expect(absent(target, 'dropped')).toBe(true);
  });

  it('says what it asks about to whoever cannot see it', async () => {
    const { target } = await drop(DIR);
    const box = byTestId(target, 'dropped');
    expect(box.getAttribute('role')).toBe('group');
    expect(box.getAttribute('aria-label')).toBe('Add this folder?');
    for (const id of ['dropped-add', 'dropped-not-now']) {
      const described = byTestId(box, id).getAttribute('aria-describedby') as string;
      expect(text(box.querySelector(`#${described}`))).toContain(DIR);
    }
  });

  it('needs no question under a listed path, and the app says what became of it', async () => {
    const first = [scope({ path: DIR })];
    const s = await kept(first);
    s.backend.addFolder.mockResolvedValueOnce(scope({ path: DIR }));
    s.backend.emit({ kind: 'dropped', path: 'C:\\Users\\me\\Projects\\' });
    await settle();
    expect(s.app.droppedFolder).toBeNull();
    expect(absent(s.target, 'dropped')).toBe(true);
    expect(s.backend.addFolder).toHaveBeenCalledWith('C:\\Users\\me\\Projects\\', 'read_write');
    expect(text(byTestId(s.target, 'folder-here'))).toBe('Already here.');
    // Made again under that path: the refusal is shown.
    s.backend.addFolder.mockRejectedValueOnce(refused);
    s.backend.emit({ kind: 'dropped', path: DIR });
    await settle();
    closeFailure(s.target);
  });

  it('is asked about when only the case of the listed path matches', async () => {
    const { app, backend, target } = await drop('C:/Users/me/projects', [scope({ path: DIR })]);
    expect(app.droppedFolder).toBe('C:/Users/me/projects');
    expect(absent(target, 'dropped')).toBe(false);
    expect(backend.addFolder).not.toHaveBeenCalled();
  });
});

describe('The keys on a folder\'s level', () => {
  const key = (el: Element, name: string, over: KeyboardEventInit = {}): boolean => {
    const e = new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...over });
    el.dispatchEvent(e);
    return e.defaultPrevented;
  };

  it('open the list where they would have changed the choice at once', async () => {
    const { target } = await screen({ scopes: [scope({ path: DIR })] });
    const select = level(target);
    const open = vi.fn();
    select.showPicker = open;
    const changing = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'PageUp', 'PageDown', 'Home', 'End', 'f', 'E'];
    for (const name of changing) expect(key(select, name), name).toBe(true);
    expect(open).toHaveBeenCalledTimes(changing.length);
    // What opens or leaves the list, and shortcuts, are left to the browser.
    for (const name of ['Enter', ' ', 'Tab', 'Escape', 'F4']) expect(key(select, name), name).toBe(false);
    for (const held of [{ altKey: true }, { ctrlKey: true }, { metaKey: true }]) expect(key(select, 'ArrowDown', held)).toBe(false);
    expect(open).toHaveBeenCalledTimes(changing.length);
  });

  it('change nothing where the list cannot be opened from a key', async () => {
    const { backend, target } = await screen({ scopes: [scope({ path: DIR })] });
    const select = level(target);
    select.showPicker = () => {
      throw new DOMException('Not allowed', 'NotAllowedError');
    };
    expect(key(select, 'ArrowUp')).toBe(true);
    expect(select.value).toBe('look');
    expect(backend.setFolderAccess).not.toHaveBeenCalled();
  });
});

describe('The level of a folder', () => {
  const everything = scope({ path: DIR, access: 'read_write', commands: true });

  it('goes down and up without a question while no program runs there', async () => {
    const { backend, target } = await kept([everything], { processes: [proc({ cwd: 'C:/Users/me/Other' })] });
    await pickLevel(level(target), 'files');
    expect(backend.setCommands).toHaveBeenLastCalledWith(DIR, false);
    expect(backend.setFolderAccess).not.toHaveBeenCalled();
    expect(level(target).value).toBe('files');
    await pickLevel(level(target), 'look');
    expect(backend.setFolderAccess).toHaveBeenLastCalledWith(DIR, 'read', undefined);
    expect(level(target).value).toBe('look');
    // Up from Look only in one step: commands are never on unless chosen.
    backend.setCommands.mockClear();
    await pickLevel(level(target), 'files');
    expect(backend.setFolderAccess).toHaveBeenLastCalledWith(DIR, 'read_write', false);
    expect(backend.setCommands).not.toHaveBeenCalled();
    expect(level(target).value).toBe('files');
    await pickLevel(level(target), 'everything');
    expect(backend.setCommands).toHaveBeenLastCalledWith(DIR, true);
    await pickLevel(level(target), 'look');
    await pickLevel(level(target), 'everything');
    expect(backend.setFolderAccess).toHaveBeenLastCalledWith(DIR, 'read_write', true);
    expect(level(target).value).toBe('everything');
    expect(absent(target, 'level-confirm')).toBe(true);
    expect(absent(target, 'folders-note')).toBe(true);
    expect(document.activeElement).toBe(level(target));
  });

  it('says why it could not change, and shows the level still in force', async () => {
    const { backend, target } = await kept([scope({ path: DIR })]);
    backend.setFolderAccess.mockRejectedValueOnce(refused);
    await pickLevel(level(target), 'everything');
    expect(level(target).value).toBe('look');
    closeFailure(target);
    await pickLevel(level(target), 'files');
    backend.setCommands.mockRejectedValueOnce(refused);
    await pickLevel(level(target), 'everything');
    expect(level(target).value).toBe('files');
    closeFailure(target);
  });

  async function running() {
    const s = await kept([everything], { processes: [proc({ cwd: `${DIR}/site` }), proc({ id: 'p2', cwd: DIR })] });
    await pickLevel(level(s.target), 'files');
    return s;
  }

  it('asks first while programs run there, and changes nothing on Cancel', async () => {
    const { backend, target } = await running();
    expect(level(target).value).toBe('everything');
    expect(level(target).disabled).toBe(true);
    expect(text(byTestId(target, 'level-confirm'))).toContain('Change this folder to Files only?');
    expect(text(byTestId(target, 'level-running'))).toBe('2 programs the AI started in this folder still run.');
    await press(buttonByText(byTestId(target, 'level-confirm'), 'Cancel'));
    expect(backend.setCommands).not.toHaveBeenCalled();
    expect(absent(target, 'level-confirm')).toBe(true);
    expect(document.activeElement).toBe(level(target));
  });

  it('stops them when that is chosen, and says so', async () => {
    const { backend, target } = await running();
    await press(byTestId(target, 'level-confirm-yes'));
    expect(backend.setCommands).toHaveBeenCalledWith(DIR, false);
    expect(backend.stopProcess).toHaveBeenCalledWith('p1');
    expect(backend.stopProcess).toHaveBeenCalledWith('p2');
    expect(text(byTestId(target, 'folders-note'))).toContain('The programs that ran in this folder were stopped.');
    await press(buttonByText(byTestId(target, 'folders-note'), 'Dismiss'));
    expect(absent(target, 'folders-note')).toBe(true);
  });

  it('keeps them running when that is chosen, and says where to stop them', async () => {
    const { backend, target } = await running();
    await press(byTestId(target, 'level-confirm-other'));
    expect(backend.stopProcess).not.toHaveBeenCalled();
    expect(text(byTestId(target, 'folders-note'))).toContain('stop them under Running');
    // Asked again for a further step down, in its own words.
    await pickLevel(level(target), 'look');
    expect(text(byTestId(target, 'level-confirm'))).toContain('Change this folder to Look only?');
  });

  it('says when one could not be stopped, not that all were', async () => {
    const { backend, target } = await running();
    backend.stopProcess.mockRejectedValueOnce({ code: 'failed', message: 'It could not be stopped.' });
    await press(byTestId(target, 'level-confirm-yes'));
    expect(absent(target, 'folders-note')).toBe(true);
    closeFailure(target, 'It could not be stopped.');
    expect(absent(target, 'folders-note')).toBe(true);
  });
});

describe('What the window keeps of folders', () => {
  it('grants for a caller that wants no word back, and takes no drop while a question is open', async () => {
    const { app, backend } = await started();
    await app.addFolder(DIR, 'read');
    expect(backend.addFolder).toHaveBeenCalledWith(DIR, 'read');
    app.quitAsked = true;
    backend.emit({ kind: 'dropped', path: DIR });
    expect(app.droppedFolder).toBeNull();
  });

  it('keeps the question of a level still while commands are being switched', async () => {
    const { app, target } = await kept([scope({ path: DIR, access: 'read_write', commands: true })], { processes: [proc({ cwd: DIR })] });
    await pickLevel(level(target), 'files');
    app.busy.add(`commands:${DIR}`);
    flushSync();
    expect(byTestId<HTMLButtonElement>(target, 'level-confirm-yes').disabled).toBe(true);
  });
});

describe('A listed folder', () => {
  it('that is gone says Missing and can only be removed', async () => {
    const { target } = await screen({ scopes: [scope({ path: 'C:/Users/me/Gone', exists: false })] });
    expect(text(byTestId(target, 'folder-missing'))).toBe('Missing. If it moved, add it again where it is now.');
    expect(absent(target, 'folder-level')).toBe(true);
    // Back again and picked, it points at the row, at its one button.
    const { backend, target: other } = await screen({ scopes: [scope({ path: DIR, exists: false })] });
    backend.addFolder.mockResolvedValueOnce(scope({ path: DIR }));
    backend.pickFolder.mockResolvedValueOnce(DIR);
    await press(byTestId(other, 'pick-folder'));
    expect(document.activeElement).toBe(byTestId(other, 'remove-folder'));
  });

  it('is removed after a question in the words of the engine', async () => {
    const { backend, target } = await kept([scope({ path: DIR })]);
    backend.folderRemoval.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'remove-folder'));
    expect(absent(target, 'remove-confirm')).toBe(true);
    closeFailure(target);
    backend.folderRemoval.mockResolvedValue({ changes: [{}], message: 'It becomes writable through C:/Users/me.' });
    expect(byTestId(target, 'remove-folder').getAttribute('aria-label')).toBe('Remove Projects');
    await press(byTestId(target, 'remove-folder'));
    expect(text(byTestId(target, 'remove-preview'))).toContain('becomes writable');
    expect(absent(target, 'remove-folder')).toBe(true);
    await press(buttonByText(byTestId(target, 'remove-confirm'), 'Cancel'));
    expect(backend.removeFolder).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(byTestId(target, 'remove-folder'));
    await press(byTestId(target, 'remove-folder'));
    backend.removeFolder.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'remove-confirm-yes'));
    closeFailure(target);
    await press(byTestId(target, 'remove-folder'));
    await press(byTestId(target, 'remove-confirm-yes'));
    expect(text(byTestId(target, 'folders-note'))).toContain('can no longer see or change this folder');
    expect(document.activeElement).toBe(byTestId(target, 'pick-folder'));
  });

  it('says nothing more when the engine has no words for a removal', async () => {
    const { backend, target } = await screen({ scopes: [scope({ path: DIR })] });
    backend.folderRemoval.mockResolvedValueOnce({ changes: [] } as never);
    await press(byTestId(target, 'remove-folder'));
    expect(text(byTestId(target, 'remove-preview'))).toBe('');
  });

  it('shows a hostile path as text', async () => {
    const { target } = await screen({ scopes: [scope({ path: `${HOSTILE.html}${HOSTILE.rtl}` }), scope({ path: HOSTILE.longPath })] });
    expect(injected(target)).toEqual([]);
    expect(target.textContent).toContain('\\u{202E}');
    expect(allByTestId(target, 'folder-row')).toHaveLength(2);
  });

  it('is looked at again while the page is open, and no longer after it is left', async () => {
    vi.useFakeTimers();
    const s = await started();
    const { destroy } = render(FoldersScreen, { app: s.app });
    const reads = (): number => s.backend.scopes.mock.calls.length;
    await vi.advanceTimersByTimeAsync(1000);
    const first = reads();
    await vi.advanceTimersByTimeAsync(4000);
    expect(reads()).toBe(first + 1);
    destroy();
    await vi.advanceTimersByTimeAsync(12_000);
    expect(reads()).toBe(first + 1);
  });
});
