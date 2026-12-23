// The ready-made tool servers: what each panel says in each state, and that
// nothing is saved before the program is there and the question is answered.
import { describe, expect, it } from 'vitest';
import ReadyServers from '../../src/screens/ReadyServers.svelte';
import type { ServerConfig, ServerStatus, Snapshot } from '../../src/lib/types.ts';
import { buttonByText, byTestId, click, fakeClipboard, render, serverStatus, settle, snapshot, started } from './helpers.ts';

async function screen(over: { config?: ServerConfig[]; status?: ServerStatus[]; snap?: Partial<Snapshot> } = {}) {
  const { app, backend } = await started(snapshot(over.snap ?? {}));
  // The engine keeps what was saved and lists it from then on.
  let held = { servers: over.config ?? [] };
  backend.mcpConfig.mockImplementation(() => Promise.resolve(held));
  backend.setMcpConfig.mockImplementation((c) => {
    held = c;
    return Promise.resolve();
  });
  backend.mcpServers.mockResolvedValue(over.status ?? []);
  await app.loadServers();
  const { target } = render(ReadyServers, { app });
  await settle();
  return { app, backend, target };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(t: ParentNode, id: string): Promise<void> {
  await settle();
  click(byTestId(t, id));
  await settle();
}

const added = (name: string): ServerConfig => ({ name, enabled: true, transport: { kind: 'http', url: 'https://example.com/mcp', headers: {} }, tools: {}, call_secs: 120, rule: 'ask' });
const sent = (backend: Awaited<ReturnType<typeof screen>>['backend']): ServerConfig[] => backend.setMcpConfig.mock.calls.at(-1)?.[0].servers ?? [];

describe('A ready-made server that is started as a program', () => {
  it('opens and closes its panel, with the focus on its heading', async () => {
    const { backend, target } = await screen();
    backend.findProgram.mockResolvedValue('/usr/bin/uvx');
    await press(target, 'ready-blender');
    expect(byTestId(target, 'ready-blender').getAttribute('aria-expanded')).toBe('true');
    expect(document.activeElement?.textContent).toBe('Connect Blender');
    await press(target, 'ready-blender');
    expect(absent(target, 'ready-panel')).toBe(true);
  });

  it('says it is looked for, and ignores the answer for a panel that was left', async () => {
    const { backend, target } = await screen();
    let answer: (path: string | null) => void = () => {};
    backend.findProgram.mockReturnValueOnce(new Promise((resolve) => (answer = resolve))).mockResolvedValue(null);
    await press(target, 'ready-blender');
    expect(byTestId(target, 'ready-launcher').textContent).toContain('Looking for uv');
    await press(target, 'ready-browser');
    answer('/usr/bin/uvx');
    await settle();
    // The browser's launcher is not there, whatever was found for Blender.
    expect(byTestId(target, 'ready-launcher').textContent).toContain('Get it from nodejs.org');
    expect(byTestId<HTMLButtonElement>(target, 'ready-connect').disabled).toBe(true);
  });

  it('says why it could not be looked for, and cannot be connected then', async () => {
    const { backend, target } = await screen();
    backend.findProgram.mockRejectedValue({ code: 'failed', message: 'PATH could not be read.' });
    await press(target, 'ready-documents');
    expect(byTestId(target, 'ready-error').textContent).toContain('PATH could not be read.');
    expect(byTestId<HTMLButtonElement>(target, 'ready-connect').disabled).toBe(true);
    click(buttonByText(byTestId(target, 'ready-error'), 'Dismiss'));
    expect(absent(target, 'ready-error')).toBe(true);
  });

  it('is connected on Windows with no launcher to install, and saves nothing on Cancel', async () => {
    const { backend, target } = await screen({ snap: { path_style: 'windows' } });
    backend.findProgram.mockResolvedValue('C:/Windows/System32/cmd.exe');
    await press(target, 'ready-roblox');
    expect(absent(target, 'ready-launcher')).toBe(true);
    await press(target, 'ready-connect');
    const question = byTestId(target, 'ready-confirm').textContent;
    expect(question).toContain('start this program with your rights');
    expect(question).not.toContain('downloads');
    click(buttonByText(byTestId(target, 'ready-confirm'), 'Cancel'));
    await settle();
    expect(backend.setMcpConfig).not.toHaveBeenCalled();
    await press(target, 'ready-connect');
    await press(target, 'ready-confirm-yes');
    expect(sent(backend)[0]?.transport).toMatchObject({ kind: 'stdio', program: 'C:/Windows/System32/cmd.exe' });
  });

  it('keeps the other servers, and says why it could not be saved', async () => {
    const { backend, target } = await screen({ config: [added('mine')] });
    backend.findProgram.mockResolvedValue('/usr/bin/npx');
    await press(target, 'ready-chrome');
    await press(target, 'ready-connect');
    backend.setMcpConfig.mockRejectedValueOnce({ code: 'refused', message: 'Nothing was saved.' });
    await press(target, 'ready-confirm-yes');
    expect(sent(backend).map((s) => s.name)).toEqual(['mine', 'chrome']);
    expect(byTestId(target, 'ready-error').textContent).toContain('Nothing was saved.');
    expect(absent(target, 'ready-confirm')).toBe(true);
    expect(absent(target, 'ready-state')).toBe(true);
  });
});

describe('A ready-made server at an address', () => {
  it('connects without a token where none is needed, and sends no header for it', async () => {
    const { backend, target } = await screen();
    await press(target, 'ready-context7');
    await press(target, 'ready-connect');
    const question = byTestId(target, 'ready-confirm').textContent;
    expect(question).toContain('is sent to this address:');
    expect(question).not.toContain('with your token');
    await press(target, 'ready-confirm-yes');
    expect(sent(backend)[0]?.transport).toEqual({ kind: 'http', url: 'https://mcp.context7.com/mcp', headers: {} });
    expect(backend.findProgram).not.toHaveBeenCalled();
    // Added: the token field is gone.
    expect(absent(target, 'ready-token')).toBe(true);
  });

  it('says a token goes with the calls when one was typed', async () => {
    const { target } = await screen();
    await press(target, 'ready-context7');
    const token = byTestId<HTMLInputElement>(target, 'ready-token');
    token.value = 'test-token';
    token.dispatchEvent(new Event('input', { bubbles: true }));
    await press(target, 'ready-connect');
    expect(byTestId(target, 'ready-confirm').textContent).toContain('with your token');
    expect(byTestId(target, 'ready-confirm').textContent).not.toContain('test-token');
  });
});

describe('A ready-made server that was added', () => {
  const at = async (status: Partial<ServerStatus> | null) => {
    const s = await screen({ config: [added('github')], status: status ? [serverStatus({ name: 'github', ...status })] : [] });
    expect(byTestId(s.target, 'ready-github').textContent).toContain('Added');
    await press(s.target, 'ready-github');
    return { ...s, state: byTestId(s.target, 'ready-state') };
  };

  it('offers something to ask once it is connected', async () => {
    const written = fakeClipboard();
    const { target, state } = await at({ state: 'ready' });
    expect(state.textContent).toContain('Connected.');
    click(buttonByText(state, 'Copy'));
    await settle();
    expect(written).toEqual(['List the open issues of my newest GitHub repository.']);
    expect(absent(target, 'ready-connect')).toBe(true);
  });

  it('says why it did not connect, and tries again on a press', async () => {
    const { backend, target, state } = await at({ state: 'failed', error: 'The address did not answer.' });
    expect(state.textContent).toContain('It did not connect.');
    expect(state.textContent).toContain('The address did not answer.');
    await press(target, 'ready-retry');
    expect(backend.reconnectMcpServer).toHaveBeenCalledWith('github');
    document.body.replaceChildren();
    const quiet = await at({ state: 'failed' });
    expect(quiet.state.querySelectorAll('p')).toHaveLength(2);
  });

  it('says it is off, or still connecting', async () => {
    for (const [status, words, name] of [
      [{ state: 'off' }, 'turned off', 'off'],
      [{ state: 'blocked' }, 'turned off', 'blocked'],
      [{ state: 'connecting' }, 'Connecting.', 'connecting'],
      [null, 'Connecting.', 'unknown'],
    ] as const) {
      const { state } = await at(status);
      expect(state.textContent).toContain(words);
      expect(state.dataset['state']).toBe(name);
      document.body.replaceChildren();
    }
  });
});
