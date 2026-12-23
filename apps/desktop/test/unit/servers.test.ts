// Tool servers (ServersScreen): what is checked before anything is saved, what
// is sent when it is, the rule and the switches of a server, and the sign-in.
import { describe, expect, it } from 'vitest';
import ServersScreen from '../../src/screens/ServersScreen.svelte';
import type { McpConfig, ServerConfig, ServerStatus, ServerTool, SignInPlan } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, click, render, serverStatus, settle, snapshot, started, type FakeBackend } from './helpers.ts';

const stdio = (over: Partial<ServerConfig> = {}): ServerConfig => ({
  name: 'notes',
  enabled: true,
  transport: { kind: 'stdio', program: '/opt/notes-server', args: ['--stdio'], env: {} },
  tools: {},
  call_secs: 120,
  rule: 'ask',
  ...over,
});

const remote = (over: Partial<ServerConfig> = {}): ServerConfig =>
  stdio({ name: 'web', transport: { kind: 'http', url: 'https://tools.example.com/mcp', headers: {} }, ...over });

const tool = (over: Partial<ServerTool> = {}): ServerTool => ({
  name: 'search',
  call_name: 'mcp.notes.search',
  description: '',
  signature: 'search()',
  enabled: true,
  allow: false,
  read_only: false,
  destructive: false,
  ...over,
});

const signIn = (over: Partial<ServerStatus['sign_in']>): ServerStatus['sign_in'] => ({ state: 'needed', stored: false, host: '', scopes: [], ...over });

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

async function screen(config: ServerConfig[] = [stdio()], status: ServerStatus[] = []): Promise<{ target: HTMLElement; backend: FakeBackend }> {
  const { app, backend } = await started(snapshot());
  // The engine keeps what was saved and lists it from then on.
  let held: McpConfig = { servers: config };
  backend.mcpConfig.mockImplementation(() => Promise.resolve(held));
  backend.setMcpConfig.mockImplementation((c) => {
    held = c;
    return Promise.resolve();
  });
  backend.mcpServers.mockResolvedValue(status);
  const { target } = render(ServersScreen, { app });
  await settle();
  return { target, backend };
}

const field = (root: ParentNode, id: string): HTMLInputElement => byTestId<HTMLInputElement>(root, id);
const absent = (root: ParentNode, id: string): boolean => root.querySelector(`[data-testid="${id}"]`) === null;

function type(root: ParentNode, id: string, value: string): void {
  const el = field(root, id);
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

async function press(root: ParentNode, id: string): Promise<void> {
  // What was typed is taken in first, as it is before a person can press.
  await settle();
  click(byTestId(root, id));
  await settle();
}

async function save(root: ParentNode): Promise<void> {
  await press(root, 'server-save');
}

/** The servers of the last save. */
const sent = (backend: FakeBackend): ServerConfig[] => backend.setMcpConfig.mock.calls.at(-1)?.[0].servers ?? [];
const refused = { code: 'refused', message: 'The list could not be saved.' };

describe('Adding and changing a tool server', () => {
  it('says what is wrong and saves nothing until it is right', async () => {
    const { target, backend } = await screen();
    await press(target, 'server-add');
    const says = async (words: string): Promise<void> => {
      await save(target);
      expect(byTestId(target, 'servers-error').textContent).toContain(words);
      expect(backend.setMcpConfig).not.toHaveBeenCalled();
      expect(absent(target, 'server-start-confirm')).toBe(true);
    };

    await says('A name is 1 to 24 small letters');
    type(target, 'server-name', 'notes');
    await says('Another server has that name.');
    type(target, 'server-name', 'other');
    for (const secs of ['0', '3601', '1.5', '']) {
      type(target, 'server-call-secs', secs);
      await says('from 1 to 3,600');
    }
    type(target, 'server-call-secs', '60');
    await says('Type the full path of the program.');
    type(target, 'server-program', 'bin/tool');
    await says('full path');
    type(target, 'server-program', '/opt/tool');
    type(target, 'server-cwd', 'relative/folder');
    await says('The folder it starts in must be given with its full path');
    type(target, 'server-cwd', '/srv');
    type(target, 'server-env', 'GOOD=1\n=nameless');
    await says('this one is not: =nameless');

    click(byTestId(target, 'server-kind-http'));
    await says('Type the address of the server');
    type(target, 'server-url', 'http://tools.example.com/mcp');
    await says('must use https');

    // The message can be closed.
    click(buttonByText(byTestId(target, 'servers-error'), 'Dismiss'));
    expect(absent(target, 'servers-error')).toBe(true);
  });

  it('starts a new program only after the question, and keeps the form when the answer is no', async () => {
    const { target, backend } = await screen([]);
    await press(target, 'server-add');
    type(target, 'server-name', ' tool ');
    type(target, 'server-program', ' /opt/tool ');
    type(target, 'server-args', '--a\n\n--b c\n');
    type(target, 'server-cwd', ' /srv ');
    type(target, 'server-env', 'A=1\n B =x=y ');
    await save(target);
    const question = byTestId(target, 'server-start-confirm');
    expect(question.textContent).toContain('start this program with your rights');
    expect(question.textContent).toContain('/opt/tool');
    click(buttonByText(question, 'Cancel'));
    await settle();
    expect(backend.setMcpConfig).not.toHaveBeenCalled();
    expect(field(target, 'server-program').value).toBe(' /opt/tool ');

    await save(target);
    await press(target, 'server-start-confirm-yes');
    expect(sent(backend)).toEqual([
      {
        name: 'tool',
        enabled: true,
        transport: { kind: 'stdio', program: '/opt/tool', args: ['--a', '--b c'], cwd: '/srv', env: { A: '1', B: 'x=y ' } },
        tools: {},
        call_secs: 120,
        rule: 'ask',
      },
    ]);
    expect(byTestId(target, 'servers-note').textContent).toContain('Server tool added.');
    expect(absent(target, 'server-form')).toBe(true);
    click(buttonByText(byTestId(target, 'servers-note'), 'Dismiss'));
    expect(absent(target, 'servers-note')).toBe(true);
  });

  it('shows a saved program as it is, and does not ask to start what already starts', async () => {
    const was = stdio({
      enabled: false,
      rule: 'block',
      call_secs: 30,
      tools: { search: { enabled: false, allow: false } },
      transport: { kind: 'stdio', program: '/opt/notes-server', args: ['--a', '--b'], cwd: '/srv', env: { A: '1', B: '2' } },
    });
    const { target, backend } = await screen([was, remote()]);
    click(allByTestId(target, 'server-edit')[0] as Element);
    await settle();
    expect(field(target, 'server-name').value).toBe('notes');
    expect(field(target, 'server-program').value).toBe('/opt/notes-server');
    expect(byTestId<HTMLTextAreaElement>(target, 'server-args').value).toBe('--a\n--b');
    expect(field(target, 'server-cwd').value).toBe('/srv');
    expect(byTestId<HTMLTextAreaElement>(target, 'server-env').value).toBe('A=1\nB=2');
    expect(field(target, 'server-call-secs').value).toBe('30');
    await save(target);
    // Nothing that starts changed: no question, and the other settings are kept.
    expect(sent(backend)).toEqual([was, remote()]);
    expect(byTestId(target, 'servers-note').textContent).toContain('Server notes changed.');
  });

  it('asks again when a saved program is changed to start something else', async () => {
    const { target, backend } = await screen();
    await press(target, 'server-edit');
    expect(field(target, 'server-cwd').value).toBe('');
    type(target, 'server-program', '/opt/other');
    await save(target);
    expect(byTestId(target, 'server-start-confirm').textContent).toContain('/opt/other');
    expect(backend.setMcpConfig).not.toHaveBeenCalled();
    await press(target, 'server-start-confirm-yes');
    expect(sent(backend)[0]?.transport).toMatchObject({ program: '/opt/other' });
  });

  it('keeps the token hidden, keeps other headers, and takes the token away when the field is emptied', async () => {
    const was = remote({ transport: { kind: 'http', url: 'https://tools.example.com/mcp', headers: { Authorization: 'Bearer secret-one', 'X-Team': 'a' } } });
    const { target, backend } = await screen([was]);
    await press(target, 'server-edit');
    expect(field(target, 'server-url').value).toBe('https://tools.example.com/mcp');
    expect(field(target, 'server-token').type).toBe('password');
    expect(field(target, 'server-token').value).toBe('secret-one');
    type(target, 'server-token', ' secret-two ');
    await save(target);
    expect(sent(backend)[0]?.transport).toEqual({ kind: 'http', url: 'https://tools.example.com/mcp', headers: { Authorization: 'Bearer secret-two', 'X-Team': 'a' } });

    await press(target, 'server-edit');
    type(target, 'server-token', '  ');
    type(target, 'server-url', ' wss://tools.example.com/socket ');
    await save(target);
    expect(sent(backend)[0]?.transport).toEqual({ kind: 'websocket', url: 'wss://tools.example.com/socket', headers: { 'X-Team': 'a' } });
  });

  it('leaves the token field empty for a header that is not a token of this kind', async () => {
    const was = remote({ transport: { kind: 'websocket', url: 'wss://tools.example.com/s', headers: { Authorization: 'Basic abc' } } });
    const { target } = await screen([was]);
    await press(target, 'server-edit');
    expect(field(target, 'server-token').value).toBe('');
    expect(field(target, 'server-kind-http').checked).toBe(true);
  });

  it('saves a new address with no program question, and can be left without saving', async () => {
    const { target, backend } = await screen([]);
    await press(target, 'server-add');
    type(target, 'server-name', 'gone');
    await press(target, 'server-cancel');
    expect(absent(target, 'server-form')).toBe(true);
    await press(target, 'server-add');
    expect(field(target, 'server-name').value).toBe('');
    type(target, 'server-name', 'web');
    click(byTestId(target, 'server-kind-http'));
    type(target, 'server-url', 'http://127.0.0.1:8000/mcp');
    await save(target);
    expect(absent(target, 'server-start-confirm')).toBe(true);
    expect(sent(backend)).toEqual([stdio({ name: 'web', transport: { kind: 'http', url: 'http://127.0.0.1:8000/mcp', headers: {} } })]);
  });

  it('keeps the form and says why when the engine refuses it', async () => {
    const { target, backend } = await screen([]);
    await press(target, 'server-add');
    type(target, 'server-name', 'web');
    click(byTestId(target, 'server-kind-http'));
    type(target, 'server-url', 'https://tools.example.com/mcp');
    backend.setMcpConfig.mockRejectedValueOnce(refused);
    await save(target);
    expect(byTestId(target, 'servers-error').textContent).toContain(refused.message);
    expect(field(target, 'server-url').value).toBe('https://tools.example.com/mcp');
    expect(absent(target, 'server-row')).toBe(true);
  });
});

describe('A program typed by name alone', () => {
  const open = async (): Promise<{ target: HTMLElement; backend: FakeBackend }> => {
    const s = await screen([]);
    await press(s.target, 'server-add');
    type(s.target, 'server-program', 'node');
    await settle();
    return s;
  };

  it('is replaced by the found path only when that is chosen', async () => {
    const { target, backend } = await open();
    backend.findProgram.mockResolvedValue('/usr/bin/node');
    await press(target, 'server-find-it');
    expect(byTestId(target, 'server-found').textContent).toContain('/usr/bin/node');
    await press(target, 'server-found-leave');
    expect(field(target, 'server-program').value).toBe('node');
    await press(target, 'server-find-it');
    await press(target, 'server-found-use');
    expect(field(target, 'server-program').value).toBe('/usr/bin/node');
    expect(absent(target, 'server-find')).toBe(true);
    expect(backend.setMcpConfig).not.toHaveBeenCalled();
  });

  it('says when it is not found, and why it could not be looked for', async () => {
    const { target, backend } = await open();
    await press(target, 'server-find-it');
    expect(byTestId(target, 'server-not-found').textContent).toContain('No program named node');
    backend.findProgram.mockRejectedValueOnce({ code: 'failed', message: 'PATH could not be read.' });
    await press(target, 'server-find-it');
    expect(byTestId(target, 'server-find-failed').textContent).toBe('PATH could not be read.');
  });

  it('is not looked up, and nothing is put in, once the field was changed at that moment', async () => {
    const { target, backend } = await open();
    backend.findProgram.mockResolvedValue('/usr/bin/node');
    const find = byTestId<HTMLButtonElement>(target, 'server-find-it');
    type(target, 'server-program', '/opt/node');
    // The press lands before the screen is drawn again.
    find.click();
    await settle();
    expect(backend.findProgram).not.toHaveBeenCalled();

    type(target, 'server-program', 'node');
    await settle();
    await press(target, 'server-find-it');
    const use = byTestId<HTMLButtonElement>(target, 'server-found-use');
    type(target, 'server-program', 'deno');
    use.click();
    await settle();
    // The path found for another name is not put in its place.
    expect(field(target, 'server-program').value).toBe('deno');
  });
});

describe('A listed server', () => {
  const ready = (over: Partial<ServerStatus> = {}): ServerStatus => serverStatus({ tools: [tool()], ...over });

  it('says each state in words', async () => {
    const names = ['a', 'b', 'c', 'd', 'e', 'f'];
    const states = ['connecting', 'off', 'blocked', 'sign_in', 'failed'] as const;
    const { target } = await screen(
      names.map((name) => stdio({ name })),
      states.map((state, i) => ready({ name: names[i] ?? '', state, server_name: '' })),
    );
    expect(allByTestId(target, 'server-state').map((e) => e.textContent.trim())).toEqual([
      'Connecting',
      'Off',
      'Blocked',
      'Sign-in needed',
      'Failed',
      'Not known yet',
    ]);
  });

  it('asks before letting it run without asking, and saves the other rules at once', async () => {
    const { target, backend } = await screen([stdio(), remote()]);
    const first = (): HTMLElement => allByTestId(target, 'server-row')[0] as HTMLElement;
    const pick = async (rule: string): Promise<void> => {
      click(byTestId(first(), `server-rule-${rule}`));
      await settle();
    };

    await pick('allow');
    // Until it is saved, the choice shown is the rule in force.
    expect(field(first(), 'server-rule-ask').checked).toBe(true);
    const question = byTestId(first(), 'server-rule-confirm');
    expect(question.textContent).toContain('run without your approval');
    click(buttonByText(question, 'Cancel'));
    await settle();
    expect(backend.setMcpConfig).not.toHaveBeenCalled();

    await pick('allow');
    await press(first(), 'server-rule-confirm-yes');
    expect(sent(backend)).toEqual([stdio({ rule: 'allow' }), remote()]);
    expect(byTestId(target, 'servers-note').textContent).toContain('notes now runs without asking in Auto mode.');
    expect(field(first(), 'server-rule-allow').checked).toBe(true);

    await pick('block');
    expect(sent(backend)[0]?.rule).toBe('block');
    expect(byTestId(target, 'servers-note').textContent).toContain('notes is blocked.');
    await pick('ask');
    expect(sent(backend)[0]?.rule).toBe('ask');
    expect(byTestId(target, 'servers-note').textContent).toContain('notes asks before each call.');
  });

  it('turns it off and on again, and says when that was not saved', async () => {
    const { target, backend } = await screen();
    await press(target, 'server-enable');
    expect(sent(backend)[0]?.enabled).toBe(false);
    expect(byTestId(target, 'servers-note').textContent).toContain('notes is off.');
    await press(target, 'server-enable');
    expect(sent(backend)[0]?.enabled).toBe(true);
    expect(byTestId(target, 'servers-note').textContent).toContain('notes is on.');
    backend.setMcpConfig.mockRejectedValueOnce(refused);
    await press(target, 'server-enable');
    expect(byTestId(target, 'servers-error').textContent).toContain(refused.message);
    // No word of success beside the failure.
    expect(absent(target, 'servers-note')).toBe(true);
    expect(byTestId(target, 'server-enable').textContent).toBe('Turn off');
  });

  it('is removed only after the question', async () => {
    const { target, backend } = await screen([stdio(), remote()]);
    click(allByTestId(target, 'server-remove')[0] as Element);
    await settle();
    click(buttonByText(byTestId(target, 'server-remove-confirm'), 'Cancel'));
    await settle();
    expect(backend.setMcpConfig).not.toHaveBeenCalled();

    click(allByTestId(target, 'server-remove')[0] as Element);
    await settle();
    backend.setMcpConfig.mockRejectedValueOnce(refused);
    await press(target, 'server-remove-confirm-yes');
    expect(byTestId(target, 'servers-error').textContent).toContain(refused.message);
    expect(allByTestId(target, 'server-row')).toHaveLength(2);

    click(allByTestId(target, 'server-remove')[0] as Element);
    await settle();
    await press(target, 'server-remove-confirm-yes');
    expect(sent(backend)).toEqual([remote()]);
    expect(byTestId(target, 'servers-note').textContent).toContain('Server notes removed.');
  });

  it('switches one tool off and on, and takes "without asking" back with no question', async () => {
    const tools = [tool({ allow: true, read_only: true }), tool({ name: 'wipe', call_name: 'mcp.notes.wipe', enabled: false, destructive: true })];
    const { target, backend } = await screen([stdio()], [ready({ tools, skipped: ['bad: its name is too long', 'other: no schema'] })]);
    await press(target, 'server-tools-toggle');
    const [search, wipe] = allByTestId(target, 'server-tool') as [HTMLElement, HTMLElement];
    expect(search.textContent).toContain('The server says it only reads.');
    expect(search.textContent).not.toContain('destroy');
    expect(search.textContent).not.toContain('The server says:');
    expect(wipe.textContent).toContain('may destroy something');
    expect(wipe.textContent).not.toContain('only reads');
    expect(field(wipe, 'tool-allow').disabled).toBe(true);
    expect(target.textContent.replace(/\s+/g, ' ')).toContain('Left out: bad: its name is too long; other: no schema');

    click(byTestId(search, 'tool-allow'));
    await settle();
    expect(absent(target, 'tool-allow-confirm')).toBe(true);
    expect(sent(backend)[0]?.tools['search']).toEqual({ enabled: true, allow: false });
    click(byTestId(target.querySelectorAll('[data-testid="server-tool"]')[0] as HTMLElement, 'tool-enabled'));
    await settle();
    expect(sent(backend)[0]?.tools['search']).toEqual({ enabled: false, allow: false });
    expect(byTestId(target, 'servers-note').textContent).toContain('mcp.notes.search is off.');
    click(byTestId(target.querySelectorAll('[data-testid="server-tool"]')[1] as HTMLElement, 'tool-enabled'));
    await settle();
    expect(sent(backend)[0]?.tools['wipe']).toEqual({ enabled: true, allow: false });
    expect(byTestId(target, 'servers-note').textContent).toContain('mcp.notes.wipe is on.');

    await press(target, 'server-tools-toggle');
    expect(absent(target, 'server-tools')).toBe(true);
  });

  it('allows nothing when the question about a tool is cancelled', async () => {
    const { target, backend } = await screen([stdio()], [ready()]);
    await press(target, 'server-tools-toggle');
    await press(target, 'tool-allow');
    expect(field(target, 'server-tool').textContent).toContain('Allow without asking');
    click(buttonByText(byTestId(target, 'tool-allow-confirm'), 'Cancel'));
    await settle();
    expect(backend.setMcpConfig).not.toHaveBeenCalled();
    expect(field(target, 'tool-allow').checked).toBe(false);
  });
});

describe('Signing in to a tool server', () => {
  const at = (over: Partial<ServerStatus['sign_in']>): ServerStatus => serverStatus({ name: 'web', state: 'sign_in', tools: [], sign_in: signIn(over) });

  it('says where the sign-in stands', async () => {
    for (const [over, words] of [
      [{ state: 'needed' }, 'Sign-in needed'],
      [{ state: 'failed', error: 'The service said no.' }, 'Sign-in failed: The service said no.'],
      [{ state: 'failed' }, 'Sign-in failed: no reason was given'],
      [{ state: 'not_needed', stored: true }, 'A sign-in is kept.'],
      [{ state: 'signed_in', stored: true, host: 'login.example.com' }, 'Signed in at login.example.com.'],
    ] as const) {
      const { target } = await screen([remote()], [at(over)]);
      const said = byTestId(target, 'sign-in-state').textContent.replace(/\s+/g, ' ');
      expect(said).toContain(words);
      expect(said).not.toContain('Allowed:');
      document.body.replaceChildren();
    }
  });

  it('offers no sign-in to a server that is off or blocked', async () => {
    for (const config of [remote({ enabled: false }), remote({ rule: 'block' })]) {
      const { target } = await screen([config], [at({ stored: true })]);
      expect(absent(target, 'sign-in')).toBe(true);
      expect(absent(target, 'sign-out')).toBe(false);
      document.body.replaceChildren();
    }
  });

  it('says why the sign-in could not be prepared', async () => {
    const { target, backend } = await screen([remote()], [at({})]);
    backend.prepareSignIn.mockRejectedValueOnce({ code: 'failed', message: 'The server gave no address.' });
    await press(target, 'sign-in');
    expect(byTestId(target, 'servers-error').textContent).toContain('The server gave no address.');
    expect(absent(target, 'sign-in-confirm')).toBe(true);
  });

  it('needs the client ID where the service registers nobody, and sends ID and secret', async () => {
    const { target, backend } = await screen([remote()], [at({})]);
    backend.prepareSignIn.mockResolvedValueOnce(plan({ registers: false, scopes: ['read', 'write'] }));
    await press(target, 'sign-in');
    expect(byTestId(target, 'sign-in-register').textContent).toContain('http://127.0.0.1/signin/x');
    expect(byTestId(target, 'sign-in-confirm').textContent).toContain('Galamay asks for: read, write');
    expect(field(target, 'sign-in-client-secret').type).toBe('password');
    await press(target, 'sign-in-confirm-yes');
    expect(byTestId(target, 'servers-error').textContent).toContain('Type the client ID');
    expect(backend.startSignIn).not.toHaveBeenCalled();
    type(target, 'sign-in-client-id', ' my-client ');
    type(target, 'sign-in-client-secret', 'test-secret');
    await press(target, 'sign-in-confirm-yes');
    expect(backend.startSignIn).toHaveBeenCalledWith('web', 'my-client', 'test-secret', false);
    expect(absent(target, 'sign-in-confirm')).toBe(true);
    expect(absent(target, 'servers-error')).toBe(true);
  });

  it('starts from the client ID known, with an empty secret each time, and can be left', async () => {
    const { target, backend } = await screen([remote()], [at({})]);
    backend.prepareSignIn.mockResolvedValue(plan({ client_id: 'known-id' }));
    await press(target, 'sign-in');
    expect(field(target, 'sign-in-client-id').value).toBe('known-id');
    type(target, 'sign-in-client-secret', 'typed');
    click(buttonByText(byTestId(target, 'sign-in-confirm'), 'Cancel'));
    await settle();
    expect(backend.startSignIn).not.toHaveBeenCalled();
    await press(target, 'sign-in');
    expect(field(target, 'sign-in-client-secret').value).toBe('');
  });

  it('shows an address that is no web address as it came', async () => {
    const { target, backend } = await screen([remote()], [at({})]);
    backend.prepareSignIn.mockResolvedValueOnce(plan({ resource_wider: 'urn:example:all' }));
    await press(target, 'sign-in');
    expect(byTestId(target, 'sign-in-wider').textContent).toContain('urn:example:all');
  });

  it('says when the browser could not be opened or the sign-in not cancelled or ended', async () => {
    const { target, backend } = await screen([remote()], [at({})]);
    backend.startSignIn.mockRejectedValueOnce({ code: 'failed', message: 'No browser opened.' });
    await press(target, 'sign-in');
    await press(target, 'sign-in-confirm-yes');
    expect(byTestId(target, 'servers-error').textContent).toContain('No browser opened.');

    const waiting = await screen([remote()], [at({ state: 'waiting', host: 'login.example.com' })]);
    waiting.backend.cancelSignIn.mockRejectedValueOnce({ code: 'failed', message: 'It could not be cancelled.' });
    await press(waiting.target, 'sign-in-cancel');
    expect(byTestId(waiting.target, 'servers-error').textContent).toContain('It could not be cancelled.');
    await press(waiting.target, 'sign-in-cancel');
    expect(absent(waiting.target, 'servers-error')).toBe(true);

    const kept = await screen([remote()], [at({ state: 'signed_in', stored: true, host: 'login.example.com' })]);
    kept.backend.signOutServer.mockRejectedValueOnce({ code: 'failed', message: 'It could not be deleted.' });
    await press(kept.target, 'sign-out');
    expect(byTestId(kept.target, 'servers-error').textContent).toContain('It could not be deleted.');
    await press(kept.target, 'sign-out');
    expect(byTestId(kept.target, 'servers-note').textContent).toContain('Signed out of web.');
    // What the service could not be told is said instead.
    kept.backend.signOutServer.mockResolvedValueOnce('Remove the access at the service yourself.');
    await press(kept.target, 'sign-out');
    expect(byTestId(kept.target, 'servers-note').textContent).toContain('Remove the access at the service yourself.');
  });
});
