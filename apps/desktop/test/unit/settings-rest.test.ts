// The blocks of Settings and Skills when a change is refused, when the engine
// is gone, when a list is read again while a form is open, and what is copied
// from them.
import type { Component } from 'svelte';
import { flushSync } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import AccessSettings from '../../src/screens/AccessSettings.svelte';
import SiteSizes from '../../src/screens/SiteSizes.svelte';
import ChatAccessBlock from '../../src/screens/ChatAccessBlock.svelte';
import CommandRules from '../../src/screens/CommandRules.svelte';
import CommandsBlock from '../../src/screens/CommandsBlock.svelte';
import ExtraToolsSettings from '../../src/screens/ExtraToolsSettings.svelte';
import HooksBlock from '../../src/screens/HooksBlock.svelte';
import InstructionFiles from '../../src/screens/InstructionFiles.svelte';
import PromptsBlock from '../../src/screens/PromptsBlock.svelte';
import ReadyServers from '../../src/screens/ReadyServers.svelte';
import RolesBlock from '../../src/screens/RolesBlock.svelte';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import ToolServerBlock from '../../src/screens/ToolServerBlock.svelte';
import { AppFailure } from '../../src/lib/backend.ts';
import type { AppState } from '../../src/lib/state.svelte.ts';
import type { ChatAccess, SavedHook, SiteSize, Snapshot } from '../../src/lib/types.ts';
import { ENDPOINT, TOOL_TOKEN, TOOL_URL, allByTestId, buttonByText, byTestId, chatLabel, click, fakeClipboard, render, scope, settle, snapshot, started, toolServerView, type FakeBackend } from './helpers.ts';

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
const words = (el: Element): string => el.textContent.replace(/\s+/g, ' ').trim();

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

/** Shows the failure by its words, then puts it away. */
async function seenAndClosed(t: ParentNode, id: string): Promise<void> {
  expect(byTestId(t, id).textContent).toContain(refused.message);
  await press(buttonByText(byTestId(t, id), 'Dismiss'));
  expect(absent(t, id)).toBe(true);
}

describe('Command rules', () => {
  const rule = { id: 'r1', program: 'git', scope: 'exact' as const, args: ['status'], added_at: 0 };

  it('send one argument per line, and none for "any arguments", whatever was typed before', async () => {
    const { target, backend } = await screen(CommandRules);
    type(target, 'rule-program', 'git');
    type(target, 'rule-args', 'log\r\n--oneline');
    await press(byTestId(target, 'rule-scope-prefix'));
    await press(byTestId(target, 'rule-add'));
    expect(backend.addCommandRule).toHaveBeenLastCalledWith({ program: 'git', scope: 'prefix', args: ['log', '--oneline'] });
    expect(field(target, 'rule-program').value).toBe('');
    type(target, 'rule-program', 'ls');
    type(target, 'rule-args', '-la');
    await press(byTestId(target, 'rule-scope-any'));
    expect(absent(target, 'rule-args')).toBe(true);
    await press(byTestId(target, 'rule-add'));
    expect(backend.addCommandRule).toHaveBeenLastCalledWith({ program: 'ls', scope: 'any', args: [] });
    type(target, 'rule-program', 'pwd');
    await press(byTestId(target, 'rule-scope-prefix'));
    await press(byTestId(target, 'rule-scope-exact'));
    await press(byTestId(target, 'rule-add'));
    expect(backend.addCommandRule).toHaveBeenLastCalledWith({ program: 'pwd', scope: 'exact', args: [] });
  });

  it('say when a rule was not added or not removed', async () => {
    const { target, backend } = await screen(CommandRules, { command_rules: [rule] }, (b) => void b.commandRules.mockResolvedValue([rule]));
    backend.removeCommandRule.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'rule-remove'));
    await seenAndClosed(target, 'rules-error');
    expect(allByTestId(target, 'rule')).toHaveLength(1);
    type(target, 'rule-program', 'git');
    backend.addCommandRule.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'rule-add'));
    expect(field(target, 'rule-program').value).toBe('git');
    await seenAndClosed(target, 'rules-error');
  });

  it('add a rule once, however often the form is sent meanwhile', async () => {
    const { target, backend } = await screen(CommandRules);
    backend.addCommandRule.mockImplementation(() => new Promise(() => undefined));
    type(target, 'rule-program', 'git');
    const form = byTestId<HTMLFormElement>(target, 'rule-form');
    form.requestSubmit();
    await settle();
    form.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true }));
    await settle();
    expect(backend.addCommandRule).toHaveBeenCalledTimes(1);
  });
});

describe('Access and result size', () => {
  const size: SiteSize = { site: 'grok', name: 'Grok', result_chars: 9000, default_chars: 9000, changed: true, min_chars: 1000, max_chars: 20_000 };

  async function change(t: HTMLElement, value: string): Promise<void> {
    const input = field(t, 'site-size-input');
    input.value = value;
    input.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
  }

  it('keeps the size in force in the box when it could not be changed or reset, and says why', async () => {
    const { target, backend } = await screen(SiteSizes, { site_sizes: [size] });
    backend.setSiteResultChars.mockRejectedValueOnce(refused);
    await change(target, '5000');
    expect(field(target, 'site-size-input').value).toBe('9000');
    await seenAndClosed(target, 'access-error');
    backend.setSiteResultChars.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'site-size-reset'));
    await seenAndClosed(target, 'access-error');
    // A site the engine no longer lists keeps the number it had.
    backend.setSiteResultChars.mockResolvedValueOnce([]);
    await change(target, '5000');
    expect(absent(target, 'access-error')).toBe(true);
  });

  it('keeps the level chosen when the lists are read again', async () => {
    const { target, app } = await screen(AccessSettings, { site_sizes: [size] });
    const chosen = field(target, 'default-access').value;
    app.siteSizes = [{ ...size }];
    flushSync();
    expect(field(target, 'default-access').value).toBe(chosen);
  });
});

describe('The optional tools', () => {
  it('stay off in the boxes while the engine is not running', async () => {
    const { target } = await screen(ExtraToolsSettings, { extra_tools: null as never });
    expect(field(target, 'extra-clipboard').checked).toBe(false);
  });

  it('say when a change was not kept, and do not show it as made', async () => {
    const { target, backend, app } = await screen(ExtraToolsSettings);
    backend.setExtraTools.mockImplementationOnce(() => {
      app.extraTools = null;
      return Promise.reject(AppFailure.from(refused));
    });
    await press(byTestId(target, 'extra-screen'));
    expect(field(target, 'extra-screen').checked).toBe(false);
    await seenAndClosed(target, 'extra-tools-error');
  });
});

describe('Chats on Home', () => {
  const access = (over: Partial<ChatAccess> = {}): ChatAccess => ({ chat: chatLabel(), access: 'full', own: false, plan: false, open: true, ...over });

  it('show every group of tools on where none is off, and keep what is chosen when read again', async () => {
    const roles = [{ name: 'Reviewer', words: '', access: 'read_only' as const, off: [] }];
    const { target, app } = await screen(ChatAccessBlock, { chat_access: [access()] }, (b) => void b.roles.mockResolvedValue(roles));
    const boxes = (): boolean[] => [...target.querySelectorAll<HTMLInputElement>('[data-testid^="chat-tools-"] , [data-testid="chat-tools"] input')].map((i) => i.checked);
    expect(boxes().filter(Boolean).length).toBeGreaterThan(0);
    app.chatAccess = [access({ off: ['git'], access: 'read_only', role: 'Reviewer' })];
    flushSync();
    expect(field(target, 'chat-tools-git').checked).toBe(false);
    expect(field(target, 'chat-tools-web').checked).toBe(true);
    expect(field(target, 'chat-level').value).toBe('read_only');
    expect(field(target, 'chat-role').value).toBe('Reviewer');
    app.chatAccess = [access()];
    flushSync();
    expect(field(target, 'chat-tools-git').checked).toBe(true);
    expect(field(target, 'chat-level').value).toBe('full');
  });
});

describe('Instruction files', () => {
  it('say why they could not be read or opened, and take no text to save over what is there', async () => {
    const { target, backend } = await screen(InstructionFiles, {}, (b) => void b.userInstructions.mockRejectedValue(refused));
    expect(byTestId<HTMLButtonElement>(target, 'user-instructions-save').disabled).toBe(true);
    await seenAndClosed(target, 'instruction-error');
    backend.openUserInstructions.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'user-instructions-open'));
    await seenAndClosed(target, 'instruction-error');
  });

  it('put the word of a save away on request, and keep the box on when the setting is unknown', async () => {
    const { target, backend, app } = await screen(InstructionFiles);
    type(target, 'user-instructions-text', 'Be brief.');
    await press(byTestId(target, 'user-instructions-save'));
    await press(buttonByText(byTestId(target, 'instruction-note'), 'Dismiss'));
    expect(absent(target, 'instruction-note')).toBe(true);
    backend.setWorkstyleSettings.mockImplementationOnce(() => {
      app.workstyleSettings = null;
      return Promise.reject(AppFailure.from(refused));
    });
    await press(byTestId(target, 'project-instructions'));
    expect(field(target, 'project-instructions').checked).toBe(true);
  });
});

describe('The tool server', () => {
  it('copies its address and its token', async () => {
    const copied = fakeClipboard();
    const { target } = await screen(ToolServerBlock, { tool_server: toolServerView({ enabled: true, url: TOOL_URL }) });
    await press(byTestId(target, 'tool-server-address-copy'));
    await press(byTestId(target, 'tool-server-token-copy'));
    expect(copied).toEqual([TOOL_URL, TOOL_TOKEN]);
  });

  it('gives no address while it has none', async () => {
    const { target } = await screen(ToolServerBlock, { tool_server: toolServerView({ enabled: true, url: null, problem: null }) });
    expect(absent(target, 'tool-server-endpoint')).toBe(true);
  });

  it('offers no other port for a problem that is not the port', async () => {
    const { target } = await screen(ToolServerBlock, { tool_server: toolServerView({ enabled: true, url: null, problem: 'It could not be started.', port_taken: false }) });
    expect(absent(target, 'tool-server-new-port')).toBe(true);
    expect(absent(target, 'tool-server-endpoint')).toBe(true);
  });
});

describe('A ready-made server on Windows', () => {
  const windows: Partial<Snapshot> = { path_style: 'windows' };

  async function ready(over: Partial<Snapshot> = windows, before: (b: FakeBackend) => void = () => {}) {
    const s = await screen(ReadyServers, over, before);
    await s.app.loadServers();
    await settle();
    return s;
  }

  it('says how to install the program that starts it, and copies each command', async () => {
    const copied = fakeClipboard();
    const { target } = await ready(windows, (b) => void b.findProgram.mockResolvedValue(null));
    await press(byTestId(target, 'ready-blender'));
    expect(words(byTestId(target, 'ready-launcher'))).toContain('press the Windows key');
    for (const copy of target.querySelectorAll('.command button')) await press(copy);
    expect(copied).toEqual(['winget install --id=astral-sh.uv -e', 'uvx mcp-for-blender install-addon']);
  });

  it('names the address the calls go to, with the limit worth knowing where there is one', async () => {
    const { target } = await ready();
    await press(byTestId(target, 'ready-context7'));
    await press(byTestId(target, 'ready-connect'));
    expect(words(byTestId(target, 'ready-confirm'))).toContain('is sent to this address:');
    await press(byTestId(target, 'ready-figma'));
    await press(byTestId(target, 'ready-connect'));
    expect(words(byTestId(target, 'ready-confirm'))).toContain('paid Dev or Full seat');
  });
});

const hook: SavedHook = { name: 'guard', when: 'before', tools: ['fs.write'], folder: null, program: '/opt/check', args: [], timeout_secs: 20, enabled: true };

describe('A form that is open while the lists are read again', () => {
  it('keeps the folder chosen for a hook', async () => {
    const { target, app } = await screen(HooksBlock, { scopes: [scope()] }, (b) => void b.hooks.mockResolvedValue({ hooks: [hook], lost: null }));
    await press(byTestId(target, 'hook-add'));
    type(target, 'hook-folder', scope().path);
    app.scopes = [scope()];
    flushSync();
    expect(field(target, 'hook-folder').value).toBe(scope().path);
  });

  it('keeps what is typed for a command and a role', async () => {
    const own = await screen(CommandsBlock, { scopes: [scope({ commands: true })] });
    await press(byTestId(own.target, 'my-command-add'));
    const folder = own.target.querySelector<HTMLInputElement>('input[list="my-command-folders"]') as HTMLInputElement;
    folder.value = '/w';
    folder.dispatchEvent(new Event('input', { bubbles: true }));
    own.app.scopes = [scope({ commands: true })];
    flushSync();
    expect(folder.value).toBe('/w');

    const roles = await screen(RolesBlock);
    await press(byTestId(roles.target, 'role-add'));
    type(roles.target, 'role-access', 'read_only');
    await press(byTestId(roles.target, 'role-tools-git'));
    await press(byTestId(roles.target, 'role-tools-git'));
    expect(field(roles.target, 'role-access').value).toBe('read_only');
    expect(field(roles.target, 'role-tools-git').checked).toBe(true);
  });
});

describe('The prompt library', () => {
  const list = [
    { name: 'review', text: 'Review it.' },
    { name: 'tests', text: 'Run the tests.' },
  ];
  const prompts = (b: FakeBackend): void => void b.prompts.mockResolvedValue(list);

  it('keeps a prompt that could not be deleted, and says why', async () => {
    const { target, backend } = await screen(PromptsBlock, {}, prompts);
    const del = (): Element => allByTestId(target, 'prompt-delete')[0] as Element;
    await press(del());
    backend.setPrompts.mockRejectedValueOnce(refused);
    await press(del());
    expect(allByTestId(target, 'prompt-row')).toHaveLength(2);
    await seenAndClosed(target, 'prompts-error');
  });

  it('closes the form of the prompt that was deleted, and a form can be left unsaved', async () => {
    const { target, backend } = await screen(PromptsBlock, {}, prompts);
    await press(allByTestId(target, 'prompt-edit')[0] as Element);
    await press(allByTestId(target, 'prompt-delete')[0] as Element);
    await press(allByTestId(target, 'prompt-delete')[0] as Element);
    expect(absent(target, 'prompt-form')).toBe(true);
    await press(byTestId(target, 'prompt-add'));
    backend.setPrompts.mockClear();
    await press(byTestId(target, 'prompt-cancel'));
    expect(absent(target, 'prompt-form')).toBe(true);
    expect(backend.setPrompts).not.toHaveBeenCalled();
  });
});

describe('Settings while the engine is not running', () => {
  it('shows the web search as it starts out, with no address', async () => {
    const s = await started(snapshot());
    s.backend.webSettings.mockRejectedValue(refused);
    await s.app.loadWebSettings();
    const { target } = render(SettingsScreen, { app: s.app, go: vi.fn(), part: 'privacy' });
    await settle();
    expect(target.querySelector<HTMLInputElement>('[data-testid="search-searxng"]')?.checked ?? false).toBe(false);
  });

  it('lets the words about control by other programs be put away', async () => {
    const control = { enabled: true, allow_send: false, allow_mode_switch: true, endpoint: ENDPOINT };
    const s = await started(snapshot({ control }));
    const { target } = render(SettingsScreen, { app: s.app, go: vi.fn(), part: 'developers' });
    await settle();
    s.backend.setControlSettings.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'control-server'));
    expect(field(target, 'control-server').checked).toBe(true);
    await seenAndClosed(target, 'control-error');
    s.backend.setControlSettings.mockResolvedValueOnce({ ...control, enabled: false, endpoint: null });
    await press(byTestId(target, 'control-server'));
    await press(buttonByText(byTestId(target, 'control-note'), 'Dismiss'));
    expect(absent(target, 'control-note')).toBe(true);
  });
});
