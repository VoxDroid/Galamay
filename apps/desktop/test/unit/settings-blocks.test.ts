// The tool server, the user's roles and the user's own commands, when the
// engine refuses or a question is answered with no.
import type { Component } from 'svelte';
import { flushSync } from 'svelte';
import { describe, expect, it } from 'vitest';
import CommandsBlock from '../../src/screens/CommandsBlock.svelte';
import RolesBlock from '../../src/screens/RolesBlock.svelte';
import ToolServerBlock from '../../src/screens/ToolServerBlock.svelte';
import { COMMAND_WORDS, ROLE_WORDS } from '../../src/lib/text.ts';
import type { AppState } from '../../src/lib/state.svelte.ts';
import type { Role, SavedCommand, Snapshot, ToolServerView } from '../../src/lib/types.ts';
import { TOOL_TOKEN, TOOL_URL, allByTestId, buttonByText, byTestId, chatLabel, click, render, scope, settle, snapshot, started, toolServerView, type FakeBackend } from './helpers.ts';

const refused = { code: 'refused', message: 'Nothing was saved.' };

async function screen(component: Component<{ app: AppState }>, over: Partial<Snapshot> = {}, before: (b: FakeBackend) => void = () => {}) {
  const s = await started(snapshot(over));
  before(s.backend);
  const shown = render(component, { app: s.app });
  await settle();
  return { ...s, ...shown };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
const field = (t: ParentNode, id: string): HTMLInputElement => byTestId<HTMLInputElement>(t, id);

async function press(t: ParentNode, id: string, nth = 0): Promise<void> {
  await settle();
  click(allByTestId(t, id)[nth] as Element);
  await settle();
}

function type(t: ParentNode, id: string, value: string): void {
  const el = field(t, id);
  el.value = value;
  el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? 'change' : 'input', { bubbles: true }));
  flushSync();
}

/** Shows the failure by its words, then closes it. */
function closeFailure(t: ParentNode, id: string, words = refused.message): void {
  expect(byTestId(t, id).textContent).toContain(words);
  click(buttonByText(byTestId(t, id), 'Dismiss'));
  expect(absent(t, id)).toBe(true);
}

describe('The tool server', () => {
  const on: ToolServerView = toolServerView({ enabled: true, url: TOOL_URL, programs: [{ id: 'program:1', chat: chatLabel(), connected_at: 1, last_used_at: 2, task: null }] });
  const box = (t: ParentNode): HTMLInputElement => byTestId<HTMLInputElement>(t, 'tool-server');

  it('cannot be switched while the engine is not running', async () => {
    const { target } = await screen(ToolServerBlock, { tool_server: null });
    expect(box(target).checked).toBe(false);
    expect(box(target).disabled).toBe(true);
    expect(absent(target, 'tool-server-new-token')).toBe(true);
  });

  it('stays off when the question is cancelled, or when it could not be turned on', async () => {
    const { backend, target } = await screen(ToolServerBlock);
    await settle();
    click(box(target));
    await settle();
    click(buttonByText(byTestId(target, 'tool-server-on-confirm'), 'Cancel'));
    await settle();
    expect(backend.setToolServer).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(box(target));
    click(box(target));
    await settle();
    backend.setToolServer.mockRejectedValueOnce(refused);
    await press(target, 'tool-server-on-confirm-yes');
    expect(box(target).checked).toBe(false);
    closeFailure(target, 'tool-server-error');
  });

  it('stays on when turning it off failed, and claims nothing', async () => {
    const { backend, target } = await screen(ToolServerBlock, { tool_server: on });
    backend.setToolServer.mockRejectedValueOnce(refused);
    await press(target, 'tool-server');
    expect(box(target).checked).toBe(true);
    expect(absent(target, 'tool-server-note')).toBe(true);
    closeFailure(target, 'tool-server-error');
    await press(target, 'tool-server');
    click(buttonByText(byTestId(target, 'tool-server-note'), 'Dismiss'));
    expect(absent(target, 'tool-server-note')).toBe(true);
  });

  it('shows the box off when the engine stopped while it was turned off', async () => {
    const { app, backend, target } = await screen(ToolServerBlock, { tool_server: on });
    let fail: (e: unknown) => void = () => {};
    backend.setToolServer.mockReturnValueOnce(new Promise((_, reject) => (fail = reject)));
    await press(target, 'tool-server');
    app.toolServer = null;
    fail(refused);
    await settle();
    expect(box(target).checked).toBe(false);
    expect(byTestId(target, 'tool-server-error').textContent).toContain(refused.message);
  });

  it('says why the token could not be shown, a new one made or a program cut off', async () => {
    const { backend, target } = await screen(ToolServerBlock, { tool_server: on });
    backend.toolServerToken.mockRejectedValueOnce(refused);
    await press(target, 'tool-server-token-toggle');
    expect(target.textContent).not.toContain(TOOL_TOKEN);
    expect(byTestId(target, 'tool-server-token-toggle').getAttribute('aria-pressed')).toBe('false');
    closeFailure(target, 'tool-server-error');

    await press(target, 'tool-server-new-token');
    click(buttonByText(byTestId(target, 'tool-server-token-confirm'), 'Cancel'));
    await settle();
    expect(backend.newToolServerToken).not.toHaveBeenCalled();
    expect(absent(target, 'tool-server-token-confirm')).toBe(true);
    await press(target, 'tool-server-new-token');
    backend.newToolServerToken.mockRejectedValueOnce(refused);
    await press(target, 'tool-server-token-confirm-yes');
    closeFailure(target, 'tool-server-error');

    backend.disconnectProgram.mockRejectedValueOnce(refused);
    await press(target, 'tool-server-disconnect');
    expect(allByTestId(target, 'tool-server-program')).toHaveLength(1);
    closeFailure(target, 'tool-server-error');
  });

  it('says why it could not move to another port', async () => {
    const { backend, target } = await screen(ToolServerBlock, { tool_server: toolServerView({ enabled: true, problem: 'The port is taken.', port_taken: true }) });
    backend.newToolServerPort.mockRejectedValueOnce(refused);
    await press(target, 'tool-server-new-port');
    closeFailure(target, 'tool-server-error');
  });
});

describe('Roles', () => {
  const reviewer: Role = { name: 'Reviewer', words: 'Only review.', access: 'read_only', off: ['git'] };
  const builder: Role = { name: 'Builder', words: '', access: 'full', off: [] };
  const list = (roles: Role[]) => (b: FakeBackend): void => void b.roles.mockResolvedValue(roles);

  it('is opened as it is and saved in its place', async () => {
    const { backend, target } = await screen(RolesBlock, {}, list([reviewer, builder]));
    expect(allByTestId(target, 'role-row')[0]?.textContent).toContain('Only review.');
    await press(target, 'role-edit');
    expect(document.activeElement).toBe(field(target, 'role-name'));
    expect([field(target, 'role-name').value, field(target, 'role-words').value, field(target, 'role-access').value]).toEqual(['Reviewer', 'Only review.', 'read_only']);
    expect(byTestId<HTMLInputElement>(target, 'role-tools-git').checked).toBe(false);
    // Turning the group on again takes it off the list of those that are off.
    await press(target, 'role-tools-git');
    type(target, 'role-name', '  Checker  ');
    type(target, 'role-words', 'a\r\nb\n');
    await press(target, 'role-save');
    expect(backend.setRoles).toHaveBeenLastCalledWith([{ name: 'Checker', words: 'a\nb', access: 'read_only', off: [] }, builder]);
    expect(absent(target, 'role-form')).toBe(true);
  });

  it('keeps the form when saving failed, and can be left', async () => {
    const { backend, target } = await screen(RolesBlock, {}, list([]));
    expect(byTestId(target, 'roles-empty').textContent).toBe(ROLE_WORDS.none);
    await press(target, 'role-add');
    expect(byTestId<HTMLButtonElement>(target, 'role-save').disabled).toBe(true);
    type(target, 'role-name', 'x');
    backend.setRoles.mockRejectedValueOnce(refused);
    await press(target, 'role-save');
    expect(field(target, 'role-name').value).toBe('x');
    closeFailure(target, 'roles-error');
    await press(target, 'role-cancel');
    expect(absent(target, 'role-form')).toBe(true);
  });

  it('is deleted on the second press, and its form with it only then', async () => {
    const { backend, target } = await screen(RolesBlock, {}, list([reviewer, builder]));
    await press(target, 'role-edit');
    await press(target, 'role-delete');
    expect(byTestId(target, 'role-delete').textContent).toBe(ROLE_WORDS.sure);
    backend.setRoles.mockRejectedValueOnce(refused);
    await press(target, 'role-delete');
    expect(absent(target, 'role-form')).toBe(false);
    await press(target, 'role-delete');
    expect(backend.setRoles).toHaveBeenLastCalledWith([builder]);
    expect(absent(target, 'role-form')).toBe(true);

    await press(target, 'role-edit');
    backend.setRoles.mockClear();
    await press(target, 'role-delete');
    expect(backend.setRoles).not.toHaveBeenCalled();
  });

  it('keeps the form of another role when one is deleted', async () => {
    const { target } = await screen(RolesBlock, {}, list([reviewer, builder]));
    await press(target, 'role-edit', 1);
    await press(target, 'role-delete');
    await press(target, 'role-delete');
    expect(field(target, 'role-name').value).toBe('Builder');
  });

  it('says when they could not be read, and offers no new one', async () => {
    const { target } = await screen(RolesBlock, {}, (b) => void b.roles.mockRejectedValue(refused));
    expect(byTestId(target, 'roles-load-error').textContent).toContain(refused.message);
    expect(absent(target, 'roles-empty')).toBe(true);
    expect(byTestId<HTMLButtonElement>(target, 'role-add').disabled).toBe(true);
  });
});

describe("The user's own commands", () => {
  const test_: SavedCommand = { name: 'test', description: 'Runs the tests', program: 'npm', args: ['test'], cwd: '/work' };
  const lint: SavedCommand = { ...test_, name: 'lint', args: [] };
  const list = (commands: SavedCommand[]) => (b: FakeBackend): void => void b.myCommands.mockResolvedValue(commands);
  const folder = scope({ path: '/work/app', access: 'read_write', commands: true });

  it('says that commands are off everywhere, and starts a new one in a folder that has them', async () => {
    const off = await screen(CommandsBlock, { scopes: [scope()] }, list([test_]));
    expect(byTestId(off.target, 'my-commands-off').textContent).toBe(COMMAND_WORDS.off);
    await press(off.target, 'my-command-add');
    expect(field(off.target, 'my-command-cwd').value).toBe('');
    document.body.replaceChildren();

    const on = await screen(CommandsBlock, { scopes: [scope(), folder] }, list([]));
    expect(byTestId(on.target, 'my-commands-empty').textContent).toBe(COMMAND_WORDS.none);
    expect(absent(on.target, 'my-commands-off')).toBe(true);
    await press(on.target, 'my-command-add');
    expect(field(on.target, 'my-command-cwd').value).toBe('/work/app');
    await press(on.target, 'my-command-cancel');
    expect(absent(on.target, 'my-command-form')).toBe(true);
  });

  it('is opened as it is and saved in its place, and keeps the form when that failed', async () => {
    const { backend, target } = await screen(CommandsBlock, { scopes: [folder] }, list([test_, lint]));
    await press(target, 'my-command-edit');
    expect(document.activeElement).toBe(field(target, 'my-command-name'));
    expect([field(target, 'my-command-name').value, field(target, 'my-command-args').value, field(target, 'my-command-cwd').value]).toEqual(['test', 'test', '/work']);
    type(target, 'my-command-name', ' my.Test ');
    type(target, 'my-command-args', 'run\r\ntest\n');
    backend.setMyCommands.mockRejectedValueOnce(refused);
    await press(target, 'my-command-save');
    expect(absent(target, 'my-command-form')).toBe(false);
    closeFailure(target, 'my-commands-error');
    await press(target, 'my-command-save');
    expect(backend.setMyCommands).toHaveBeenLastCalledWith([{ ...test_, args: ['run', 'test'] }, lint]);
    expect(absent(target, 'my-command-form')).toBe(true);
  });

  it('is deleted on the second press, its own form with it', async () => {
    const { backend, target } = await screen(CommandsBlock, { scopes: [folder] }, list([test_, lint]));
    await press(target, 'my-command-edit');
    await press(target, 'my-command-delete');
    backend.setMyCommands.mockRejectedValueOnce(refused);
    await press(target, 'my-command-delete');
    expect(byTestId(target, 'my-command-delete').textContent).toBe(COMMAND_WORDS.sure);
    expect(absent(target, 'my-command-form')).toBe(false);
    await press(target, 'my-command-delete');
    expect(backend.setMyCommands).toHaveBeenLastCalledWith([lint]);
    expect(absent(target, 'my-command-form')).toBe(true);
  });

  it('keeps the form of another command when one is deleted', async () => {
    const { target } = await screen(CommandsBlock, { scopes: [folder] }, list([test_, lint]));
    await press(target, 'my-command-edit', 1);
    await press(target, 'my-command-delete');
    await press(target, 'my-command-delete');
    expect(field(target, 'my-command-name').value).toBe('lint');
  });

  it('says when they could not be read, and offers no new one', async () => {
    const { target } = await screen(CommandsBlock, {}, (b) => void b.myCommands.mockRejectedValue(refused));
    expect(byTestId(target, 'my-commands-load-error').textContent).toContain(refused.message);
    expect(byTestId<HTMLButtonElement>(target, 'my-command-add').disabled).toBe(true);
    expect(absent(target, 'my-commands-empty')).toBe(true);
  });
});
