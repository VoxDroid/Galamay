// Tool servers: a question or a save that is still under way while the user
// goes on, and what the screen says when the list cannot be read or a sign-in
// names several hosts.
import { describe, expect, it } from 'vitest';
import ServersScreen from '../../src/screens/ServersScreen.svelte';
import type { McpConfig, ServerConfig, ServerStatus, SignInPlan } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, click, render, serverStatus, settle, snapshot, started } from './helpers.ts';

const stdio = (over: Partial<ServerConfig> = {}): ServerConfig => ({
  name: 'notes',
  enabled: true,
  transport: { kind: 'stdio', program: '/opt/notes-server', args: [], env: {} },
  tools: {},
  call_secs: 120,
  rule: 'ask',
  ...over,
});

const remote = (over: Partial<ServerConfig> = {}): ServerConfig =>
  stdio({ name: 'web', transport: { kind: 'http', url: 'https://tools.example.com/mcp', headers: { Authorization: 'Bearer kept-token' } }, ...over });

const plan = (over: Partial<SignInPlan> = {}): SignInPlan => ({
  host: 'login.example.com',
  server_host: 'login.example.com',
  other_host: false,
  registers: true,
  client_id: '',
  redirect_address: 'http://127.0.0.1/signin/x',
  scopes: [],
  other_hosts: [],
  apart: [],
  resource_wider: null,
  ...over,
});

async function screen(config: ServerConfig[], status: ServerStatus[] = []) {
  const s = await started(snapshot());
  let held: McpConfig = { servers: config };
  s.backend.mcpConfig.mockImplementation(() => Promise.resolve(held));
  s.backend.setMcpConfig.mockImplementation((c) => {
    held = c;
    return Promise.resolve();
  });
  s.backend.mcpServers.mockResolvedValue(status);
  const { target } = render(ServersScreen, { app: s.app });
  await settle();
  return { ...s, target, saved: (): ServerConfig[] => held.servers };
}

const absent = (root: ParentNode, id: string): boolean => root.querySelector(`[data-testid="${id}"]`) === null;

function type(root: ParentNode, id: string, value: string): void {
  const el = byTestId<HTMLInputElement>(root, id);
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

const row = (root: ParentNode, name: string): HTMLElement => {
  const found = allByTestId(root, 'server-row').find((r) => r.dataset['name'] === name);
  if (!found) throw new Error(`no server ${name}`);
  return found;
};

const shape = (servers: ServerConfig[]): string[] =>
  servers.map((s) => `${s.name}:${s.transport.kind === 'stdio' ? s.transport.program : s.transport.url}`);

describe('The question before a program is started', () => {
  it('never writes over another server when Edit is pressed while it is open', async () => {
    const { target, saved } = await screen([remote()]);
    await press(byTestId(target, 'server-add'));
    type(target, 'server-name', 'files');
    type(target, 'server-program', '/opt/files-server');
    await press(byTestId(target, 'server-save'));
    expect(byTestId(target, 'server-start-confirm').textContent).toContain('Start files as a tool server?');
    await press(byTestId(row(target, 'web'), 'server-edit'));
    const yes = target.querySelector('[data-testid="server-start-confirm-yes"]');
    if (yes) await press(yes);
    // The address server and its token are still there, whatever became of the new one.
    expect(shape(saved())).toContain('web:https://tools.example.com/mcp');
  });
});

describe('A server removed while its form is open', () => {
  it('closes that form, which could no longer save anything', async () => {
    const { target, saved } = await screen([stdio()]);
    await press(byTestId(target, 'server-edit'));
    await press(byTestId(target, 'server-remove'));
    await press(byTestId(target, 'server-remove-confirm-yes'));
    expect(saved()).toEqual([]);
    expect(absent(target, 'server-form')).toBe(true);
    expect(byTestId(target, 'servers-note').textContent).toContain('removed');
  });
});

describe('The question before a server is allowed', () => {
  it('goes away when another rule is chosen instead', async () => {
    const { target, saved } = await screen([remote()]);
    await press(byTestId(target, 'server-rule-allow'));
    expect(absent(target, 'server-rule-confirm')).toBe(false);
    await press(byTestId(target, 'server-rule-block'));
    expect(absent(target, 'server-rule-confirm')).toBe(true);
    expect(saved()[0]?.rule).toBe('block');
  });
});

describe('A save that is still under way', () => {
  it('does not close the next form the user has opened meanwhile', async () => {
    const { target, backend } = await screen([]);
    let answer: () => void = () => undefined;
    backend.setMcpConfig.mockImplementationOnce(() => new Promise<void>((done) => (answer = done)));
    await press(byTestId(target, 'server-add'));
    type(target, 'server-name', 'first');
    click(byTestId(target, 'server-kind-http'));
    await settle();
    type(target, 'server-url', 'https://one.example.com/mcp');
    await press(byTestId(target, 'server-save'));
    await press(byTestId(target, 'server-cancel'));
    await press(byTestId(target, 'server-add'));
    type(target, 'server-name', 'second');
    answer();
    await settle();
    expect(absent(target, 'server-form')).toBe(false);
  });
});

describe('The list of tool servers', () => {
  it('says why it could not be read, and offers no empty list to save over', async () => {
    const s = await started(snapshot());
    s.backend.mcpConfig.mockRejectedValue({ code: 'engine_down', message: 'Galamay is not running.' });
    const { target } = render(ServersScreen, { app: s.app });
    await settle();
    expect(byTestId(target, 'servers-load-error').textContent).toContain('Galamay is not running.');
    expect(byTestId<HTMLButtonElement>(target, 'server-add').disabled).toBe(true);
    expect(s.backend.setMcpConfig).not.toHaveBeenCalled();
  });

  it('shows the form of an address server without a token field filled from no header', async () => {
    const { target } = await screen([remote({ transport: { kind: 'websocket', url: 'wss://tools.example.com/ws', headers: {} } })]);
    await press(byTestId(target, 'server-edit'));
    expect(byTestId<HTMLInputElement>(target, 'server-token').value).toBe('');
    expect(byTestId<HTMLInputElement>(target, 'server-url').value).toBe('wss://tools.example.com/ws');
  });

  it('keeps the rule shown in force when its group cannot be found any more', async () => {
    const { target, saved } = await screen([stdio()]);
    const block = byTestId<HTMLInputElement>(target, 'server-rule-block');
    // The radios have left their group: the page was redrawn under the press.
    const fieldset = block.closest('fieldset') as HTMLFieldSetElement;
    const closest = block.closest.bind(block);
    block.closest = (selector: string) => (selector === 'fieldset' ? null : closest(selector));
    block.checked = true;
    block.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
    expect(fieldset).toBeTruthy();
    expect(saved()[0]?.rule).toBe('block');
  });
});

describe('A sign-in that names more than one host', () => {
  it('names every host that is apart, joined in words, and who does what', async () => {
    const s = await screen(
      [remote()],
      [serverStatus({ name: 'web', state: 'sign_in', sign_in: { state: 'needed', stored: false, host: '', scopes: [] } })],
    );
    s.backend.prepareSignIn.mockResolvedValue(
      plan({
        apart: ['tokens.example.net', 'register.example.org'],
        other_hosts: [
          { role: 'tokens', host: 'tokens.example.net' },
          { role: 'registration', host: 'register.example.org' },
          { role: 'sign_out', host: 'out.example.org' },
          { role: 'issuer', host: 'accounts.example.com' },
        ],
      }),
    );
    await press(byTestId(s.target, 'sign-in'));
    const warning = byTestId(s.target, 'sign-in-apart').textContent.replace(/\s+/g, ' ');
    expect(warning).toContain('tokens.example.net and register.example.org');
    const hosts = [...byTestId(s.target, 'sign-in-hosts').querySelectorAll('li')].map((li) => li.textContent.replace(/\s+/g, ' ').trim());
    expect(hosts).toEqual([
      'Gives Galamay the access: tokens.example.net',
      'Registers Galamay: register.example.org',
      'Ends the sign-in: out.example.org',
      'The account service: accounts.example.com',
    ]);
    await press(buttonByText(byTestId(s.target, 'sign-in-confirm'), 'Open the page anyway'));
    expect(s.backend.startSignIn).toHaveBeenCalledWith('web', null, null, true);
  });

  it('shows the host of a wider resource whole and the rest beside it', async () => {
    const s = await screen(
      [remote()],
      [serverStatus({ name: 'web', state: 'sign_in', sign_in: { state: 'failed', stored: true, host: '', scopes: [] } })],
    );
    s.backend.prepareSignIn.mockResolvedValue(plan({ resource_wider: 'https://api.example.com' }));
    expect(byTestId(s.target, 'sign-in-state').textContent).toContain('no reason was given');
    await press(byTestId(s.target, 'sign-in'));
    expect(byTestId(s.target, 'sign-in-wider').textContent.replace(/\s+/g, ' ')).toContain('all of https://api.example.com, not only');
  });
});

describe('A program looked for in the folders of PATH', () => {
  it('names the program it looked for, found or not', async () => {
    const { target, backend } = await screen([]);
    await press(byTestId(target, 'server-add'));
    type(target, 'server-program', 'uvx');
    await settle();
    backend.findProgram.mockResolvedValueOnce('/usr/bin/uvx');
    await press(byTestId(target, 'server-find-it'));
    expect(byTestId(target, 'server-found').textContent.replace(/\s+/g, ' ')).toContain('uvx was found here: /usr/bin/uvx');
    await press(byTestId(target, 'server-found-leave'));
    expect(byTestId<HTMLInputElement>(target, 'server-program').value).toBe('uvx');
    await press(byTestId(target, 'server-find-it'));
    expect(byTestId(target, 'server-not-found').textContent).toContain('No program named uvx');
  });
});
