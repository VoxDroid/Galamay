// The user's hooks: programs that run before or after a tool. What is saved
// when one is changed, moved, switched or deleted, and what stays when not.
import { flushSync } from 'svelte';
import { describe, expect, it } from 'vitest';
import HooksBlock from '../../src/screens/HooksBlock.svelte';
import { HOOK_WORDS } from '../../src/lib/text.ts';
import type { HookList, SavedHook, Snapshot } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, click, render, scope, settle, snapshot, started } from './helpers.ts';

const hook = (over: Partial<SavedHook> = {}): SavedHook => ({
  name: 'guard',
  when: 'before',
  tools: ['fs.write', 'fs.edit'],
  folder: null,
  program: '/opt/check',
  args: ['--strict', 'two words'],
  timeout_secs: 20,
  enabled: true,
  ...over,
});
const fmt = hook({ name: 'fmt', when: 'after', folder: '/home/me/Old', args: [], enabled: false });
const refused = { code: 'refused', message: 'Nothing was saved.' };

async function screen(list: HookList = { hooks: [hook(), fmt], lost: null }, over: Partial<Snapshot> = {}) {
  const s = await started(snapshot(over));
  s.backend.hooks.mockResolvedValue(list);
  const shown = render(HooksBlock, { app: s.app });
  await settle();
  return { ...s, ...shown };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
const field = (t: ParentNode, id: string): HTMLInputElement => byTestId<HTMLInputElement>(t, id);

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

function type(t: ParentNode, id: string, value: string): void {
  const el = field(t, id);
  el.value = value;
  el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? 'change' : 'input', { bubbles: true }));
  flushSync();
}

const nth = (t: ParentNode, id: string, i: number): HTMLElement => allByTestId(t, id)[i] as HTMLElement;

describe('A listed hook', () => {
  it('says what it is for, and its folder when it has one', async () => {
    const { target } = await screen();
    expect(nth(target, 'hook-row', 0).textContent).not.toContain('only for');
    expect(nth(target, 'hook-row', 1).textContent.replace(/\s+/g, ' ')).toContain('only for /home/me/Old');
    expect(byTestId<HTMLInputElement>(nth(target, 'hook-row', 1), 'hook-on').checked).toBe(false);
    // The first cannot go up and the last cannot go down.
    expect((nth(target, 'hook-up', 0) as HTMLButtonElement).disabled).toBe(true);
    expect((nth(target, 'hook-down', 1) as HTMLButtonElement).disabled).toBe(true);
  });

  it('is moved down, and keeps its place when that is not saved', async () => {
    const { backend, target } = await screen();
    backend.setHooks.mockRejectedValueOnce(refused);
    await press(nth(target, 'hook-down', 0));
    expect(allByTestId(target, 'hook-row').map((r) => r.dataset['name'])).toEqual(['guard', 'fmt']);
    expect(byTestId(target, 'hooks-error').textContent).toContain(refused.message);
    click(buttonByText(byTestId(target, 'hooks-error'), 'Dismiss'));
    expect(absent(target, 'hooks-error')).toBe(true);
    await press(nth(target, 'hook-down', 0));
    expect(backend.setHooks).toHaveBeenLastCalledWith([fmt, hook()]);
    expect(allByTestId(target, 'hook-row').map((r) => r.dataset['name'])).toEqual(['fmt', 'guard']);
  });

  it('stays as it was when switching it was not saved', async () => {
    const { backend, target } = await screen();
    backend.setHooks.mockRejectedValueOnce(refused);
    await press(nth(target, 'hook-on', 0));
    expect((nth(target, 'hook-on', 0) as HTMLInputElement).checked).toBe(true);
    await press(nth(target, 'hook-on', 1));
    expect(backend.setHooks).toHaveBeenLastCalledWith([hook(), { ...fmt, enabled: true }]);
    expect((nth(target, 'hook-on', 1) as HTMLInputElement).checked).toBe(true);
  });

  it('is opened as it is, keeps its place and its switch when saved, and keeps an ungranted folder', async () => {
    const { backend, target } = await screen(undefined, { scopes: [scope({ path: '/home/me/New' })] });
    await press(nth(target, 'hook-edit', 1));
    expect(document.activeElement).toBe(field(target, 'hook-name'));
    expect([field(target, 'hook-name').value, field(target, 'hook-when').value, field(target, 'hook-tools').value]).toEqual(['fmt', 'after', 'fs.write\nfs.edit']);
    expect([field(target, 'hook-folder').value, field(target, 'hook-program').value, field(target, 'hook-time').value]).toEqual(['/home/me/Old', '/opt/check', '20']);
    expect([...byTestId<HTMLSelectElement>(target, 'hook-folder').options].map((o) => o.value)).toEqual(['', '/home/me/New', '/home/me/Old']);
    type(target, 'hook-time', '  ');
    await press(byTestId(target, 'hook-save'));
    // An empty time limit is the usual 10 seconds.
    expect(backend.setHooks).toHaveBeenLastCalledWith([hook(), { ...fmt, tools: ['fs.write', 'fs.edit'], timeout_secs: 10 }]);
    expect(absent(target, 'hook-form')).toBe(true);

    await press(nth(target, 'hook-edit', 0));
    expect(field(target, 'hook-args').value).toBe('--strict\ntwo words');
    type(target, 'hook-folder', '/home/me/New');
    type(target, 'hook-when', 'after');
    await press(byTestId(target, 'hook-save'));
    expect(backend.setHooks).toHaveBeenLastCalledWith([hook({ folder: '/home/me/New', when: 'after' }), expect.objectContaining({ name: 'fmt' })]);
  });

  it('is deleted on the second press, its open form with it, and stays armed when not saved', async () => {
    const { backend, target } = await screen();
    await press(nth(target, 'hook-edit', 0));
    await press(nth(target, 'hook-delete', 0));
    expect(nth(target, 'hook-delete', 0).textContent).toBe(HOOK_WORDS.sure);
    backend.setHooks.mockRejectedValueOnce(refused);
    await press(nth(target, 'hook-delete', 0));
    expect(nth(target, 'hook-delete', 0).textContent).toBe(HOOK_WORDS.sure);
    expect(absent(target, 'hook-form')).toBe(false);
    await press(nth(target, 'hook-delete', 0));
    expect(backend.setHooks).toHaveBeenLastCalledWith([fmt]);
    expect(absent(target, 'hook-form')).toBe(true);
  });

  it('is deleted without closing the form of another one', async () => {
    const { target } = await screen();
    await press(nth(target, 'hook-edit', 1));
    await press(nth(target, 'hook-delete', 0));
    await press(nth(target, 'hook-delete', 0));
    expect(field(target, 'hook-name').value).toBe('fmt');
    await press(byTestId(target, 'hook-cancel'));
    expect(absent(target, 'hook-form')).toBe(true);
  });

  it('refuses a time limit that is not a whole number from 1 to 60', async () => {
    const { backend, target } = await screen();
    await press(nth(target, 'hook-edit', 0));
    for (const time of ['0', '61', '1.5', 'ten']) {
      type(target, 'hook-time', time);
      await press(byTestId(target, 'hook-save'));
      expect(byTestId(target, 'hooks-error').textContent).toContain('from 1 to 60');
    }
    expect(backend.setHooks).not.toHaveBeenCalled();
  });
});

describe('When the hooks could not be read', () => {
  it('says so, adds nothing and does not claim there are none', async () => {
    const { app, backend } = await started(snapshot());
    backend.hooks.mockRejectedValue({ code: 'failed', message: 'The hooks could not be read.' });
    const { target } = render(HooksBlock, { app });
    await settle();
    expect(byTestId(target, 'hooks-load-error').textContent).toContain('could not be read');
    expect(absent(target, 'hooks-empty')).toBe(true);
    expect(byTestId<HTMLButtonElement>(target, 'hook-add').disabled).toBe(true);
    expect(backend.setHooks).not.toHaveBeenCalled();
  });
});
