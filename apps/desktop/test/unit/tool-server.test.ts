// Settings, "Tool server": other programs on this computer using Galamay's
// tools. And how what belongs to such a program is marked.
import { describe, expect, it } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import ChatAccessBlock from '../../src/screens/ChatAccessBlock.svelte';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import { CONTROL_WORDS, FROM_PROGRAM, PROGRAM_ACCESS_WORDS, TOOL_SERVER_WORDS } from '../../src/lib/text.ts';
import type { ChatLabel, ConnectedProgram } from '../../src/lib/types.ts';
import {
  TOOL_TOKEN,
  TOOL_URL,
  approval,
  byTestId,
  chatLabel,
  click,
  fakeClipboard,
  preview,
  render,
  settle,
  snapshot,
  started,
  toolServerView,
} from './helpers.ts';

const text = (el: Element): string => el.textContent.replace(/\s+/g, ' ').trim();

const PROGRAM: ChatLabel = chatLabel({
  chat: 'program:0123456789abcdef',
  site: 'program',
  site_name: 'Another program',
  title: 'calls itself "editor"',
});

const connected: ConnectedProgram = {
  id: 'program:0123456789abcdef',
  chat: PROGRAM,
  connected_at: 1_765_180_800_000,
  last_used_at: 1_765_180_900_000,
  task: null,
};

const running = snapshot({ tool_server: toolServerView({ enabled: true, url: TOOL_URL, programs: [connected] }) });

describe('Settings: the tool server', () => {
  it('is off, is told apart from the control server, and asks before it is turned on', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const box = byTestId<HTMLInputElement>(target, 'tool-server');
    expect(box.checked).toBe(false);
    const block = byTestId(target, 'tool-server-settings');
    expect(block.querySelector('legend')?.textContent).toBe(TOOL_SERVER_WORDS.legend);
    expect(TOOL_SERVER_WORDS.legend).not.toBe(CONTROL_WORDS.label);
    expect(text(byTestId(target, 'tool-server-help'))).toContain('under your approval mode, with History and Undo');

    click(box);
    await settle();
    expect(backend.setToolServer).not.toHaveBeenCalled();
    expect(box.checked).toBe(false);
    expect(text(byTestId(target, 'tool-server-on-confirm'))).toContain('starts read only');

    click(byTestId(target, 'tool-server-on-confirm-yes'));
    await settle();
    expect(backend.setToolServer).toHaveBeenLastCalledWith(true);
    expect(backend.setControlSettings).not.toHaveBeenCalled();
    expect(box.checked).toBe(true);
    expect(byTestId(target, 'tool-server-address').textContent).toBe(TOOL_URL);
    expect(text(byTestId(target, 'tool-server-add'))).toContain('a header named Authorization');
    expect(text(byTestId(target, 'tool-server-none'))).toBe(TOOL_SERVER_WORDS.none);

    click(box);
    await settle();
    expect(backend.setToolServer).toHaveBeenLastCalledWith(false);
    expect(text(byTestId(target, 'tool-server-note'))).toContain(TOOL_SERVER_WORDS.turnedOff);
  });

  it('asks for the token only when Show or Copy is pressed, and asks before a new one', async () => {
    const written = fakeClipboard();
    const { app, backend } = await started(running);
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    expect(backend.toolServerToken).not.toHaveBeenCalled();
    expect(byTestId(target, 'tool-server-token').textContent).not.toContain('b');

    click(byTestId(target, 'tool-server-token-toggle'));
    await settle();
    expect(byTestId(target, 'tool-server-token').textContent).toBe(TOOL_TOKEN);
    click(byTestId(target, 'tool-server-token-toggle'));
    await settle();
    expect(byTestId(target, 'tool-server-token').textContent).not.toContain('b');

    click(byTestId(target, 'tool-server-token-copy'));
    await settle();
    expect(written).toEqual([TOOL_TOKEN]);

    click(byTestId(target, 'tool-server-new-token'));
    await settle();
    expect(backend.newToolServerToken).not.toHaveBeenCalled();
    expect(text(byTestId(target, 'tool-server-token-confirm'))).toContain('Every program that has the old token is cut off');
    click(byTestId(target, 'tool-server-token-confirm-yes'));
    await settle();
    expect(backend.newToolServerToken).toHaveBeenCalledTimes(1);
  });

  it('lists the connected programs with their last use, and disconnects one', async () => {
    const { app, backend } = await started(running);
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const item = byTestId(target, 'tool-server-program');
    expect(text(item)).toContain('Another program: calls itself "editor"');
    expect(text(item)).toContain('Last used');
    click(byTestId(target, 'tool-server-disconnect'));
    await settle();
    expect(backend.disconnectProgram).toHaveBeenLastCalledWith(connected.id);
    expect(target.querySelector('[data-testid="tool-server-program"]')).toBeNull();
  });

  it('offers a new token also while the port is taken', async () => {
    const problem = 'Port 49321 on this computer cannot be used: press New token.';
    const { app, backend } = await started(snapshot({ tool_server: toolServerView({ enabled: true, problem, port_taken: true }) }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    click(byTestId(target, 'tool-server-new-token'));
    await settle();
    click(byTestId(target, 'tool-server-token-confirm-yes'));
    await settle();
    expect(backend.newToolServerToken).toHaveBeenCalledTimes(1);
  });

  it('says that it will be on again when switching it off could not be saved', async () => {
    const problem = 'The tool server is off now, but that could not be saved, so it will be on again when Galamay next starts.';
    const { app, backend } = await started(running);
    backend.setToolServer.mockResolvedValueOnce(toolServerView({ problem }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const box = byTestId<HTMLInputElement>(target, 'tool-server');
    click(box);
    await settle();
    expect(box.checked).toBe(false);
    expect(text(byTestId(target, 'tool-server-problem'))).toContain('on again');
    expect(target.querySelector('[data-testid="tool-server-note"]')).toBeNull();
  });

  it('says that the port is taken and moves only when the user asks', async () => {
    const problem = 'The tool server could not start: port 49321 is in use.';
    const { app, backend } = await started(snapshot({ tool_server: toolServerView({ enabled: true, problem, port_taken: true }) }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    expect(text(byTestId(target, 'tool-server-problem'))).toContain(problem);
    expect(target.querySelector('[data-testid="tool-server-endpoint"]')).toBeNull();
    expect(backend.newToolServerPort).not.toHaveBeenCalled();
    click(byTestId(target, 'tool-server-new-port'));
    await settle();
    expect(backend.newToolServerPort).toHaveBeenCalledTimes(1);
    expect(byTestId(target, 'tool-server-address').textContent).toBe(TOOL_URL);
  });
});

describe('What belongs to a connected program', () => {
  it('is marked on its request as not from a browser chat', async () => {
    const task = 't0000000000000001';
    const { app } = await started(snapshot({ approvals: [{ ...approval(task, [preview()], PROGRAM), tab: -1 }] }));
    const { target } = render(ApprovalsScreen, { app });
    expect(text(byTestId(target, 'approval-from-program'))).toBe(FROM_PROGRAM);
    expect(text(byTestId(target, 'approval-chat'))).toContain('calls itself "editor"');
    expect(text(byTestId(target, 'approval-chat'))).not.toContain('From the chat');
  });

  it('has its level in Chat access, without a role or a plan switch', async () => {
    const { app } = await started(
      snapshot({ chat_access: [{ chat: PROGRAM, access: 'read_only', own: false, plan: false, off: [], open: true }] }),
    );
    const { target } = render(ChatAccessBlock, { app });
    expect(text(byTestId(target, 'chat-access-note'))).toBe(PROGRAM_ACCESS_WORDS.starts);
    expect(byTestId<HTMLSelectElement>(target, 'chat-level').value).toBe('read_only');
    expect(target.querySelector('[data-testid="chat-plan"]')).toBeNull();
  });
});
