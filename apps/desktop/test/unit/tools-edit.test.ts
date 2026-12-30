// "Edit by hand" and signing in: every field of a saved tool server, what is
// checked before it is saved, and the question before a program that would be
// started differently.
import { describe, expect, it } from 'vitest';
import ServersScreen from '../../src/screens/ServersScreen.svelte';
import type { McpConfig, ServerConfig, ServerStatus, SignInPlan } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, click, render, serverStatus, settle, snapshot, started } from './helpers.ts';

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
  stdio({ name: 'web', transport: { kind: 'http', url: 'https://tools.example.com/mcp', headers: { Authorization: 'Bearer kept-token', 'X-Team': 'a' } }, ...over });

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
const text = (el: Element): string => el.textContent.replace(/\s+/gu, ' ').trim();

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

const card = (root: ParentNode, name: string): HTMLElement => {
  const found = allByTestId(root, 'server-row').find((r) => r.dataset['name'] === name);
  if (!found) throw new Error(`no server ${name}`);
  return found;
};

const edit = async (root: ParentNode, name: string): Promise<void> => press(byTestId(card(root, name), 'server-edit'));
const save = async (root: ParentNode): Promise<void> => {
  await settle();
  byTestId<HTMLFormElement>(root, 'server-form').dispatchEvent(new SubmitEvent('submit', { cancelable: true, bubbles: true }));
  await settle();
};

describe('Editing a tool server by hand', () => {
  it('says what is wrong and saves nothing until it is right', async () => {
    const { target, saved, backend } = await screen([stdio(), stdio({ name: 'other' })]);
    await edit(target, 'notes');
    expect(document.activeElement).toBe(byTestId(target, 'server-name'));
    const says = async (words: string): Promise<void> => {
      await save(target);
      expect(text(byTestId(target, 'server-form-error'))).toContain(words);
      expect(backend.setMcpConfig).not.toHaveBeenCalled();
      expect(absent(target, 'server-start-confirm')).toBe(true);
    };
    type(target, 'server-name', 'No');
    await says('A name is 1 to 24 small letters');
    type(target, 'server-name', 'other');
    await says('Another server has that name.');
    type(target, 'server-name', 'notes');
    for (const secs of ['0', '3601', '1.5', '']) {
      type(target, 'server-call-secs', secs);
      await says('from 1 to 3,600');
    }
    type(target, 'server-call-secs', '60');
    type(target, 'server-program', ' ');
    await says('Type the full path of the program.');
    type(target, 'server-program', 'bin/tool');
    await says('full path');
    type(target, 'server-program', '/opt/tool');
    type(target, 'server-cwd', 'relative/folder');
    await says('The folder it starts in must be given with its full path');
    type(target, 'server-cwd', '/srv');
    type(target, 'server-env', 'GOOD=1\n=nameless');
    await says('this one is not: =nameless');
    await press(byTestId(target, 'server-kind-http'));
    type(target, 'server-url', ' ');
    await says('Type the address of the server');
    type(target, 'server-url', 'http://tools.example.com/mcp');
    await says('must use https');
    await press(buttonByText(byTestId(target, 'server-form-error'), 'Dismiss'));
    expect(absent(target, 'server-form-error')).toBe(true);
    await press(byTestId(target, 'server-kind-stdio'));
    expect(byTestId<HTMLInputElement>(target, 'server-program').value).toBe('/opt/tool');
    expect(saved()[0]).toEqual(stdio());
  });

  it('asks before a program is started differently, and keeps the form when the answer is no', async () => {
    const { target, saved } = await screen([stdio()]);
    await edit(target, 'notes');
    type(target, 'server-args', '--a\n\n--b c\n');
    type(target, 'server-cwd', ' /srv ');
    type(target, 'server-env', 'A=1\n B =x=y ');
    await save(target);
    const question = byTestId(target, 'server-start-confirm');
    expect(question.textContent).toContain('start this program with your rights');
    expect(question.textContent).toContain('/opt/notes-server');
    await press(buttonByText(question, 'Cancel'));
    expect(saved()).toEqual([stdio()]);
    await save(target);
    await press(byTestId(target, 'server-start-confirm-yes'));
    expect(saved()).toEqual([stdio({ transport: { kind: 'stdio', program: '/opt/notes-server', args: ['--a', '--b c'], cwd: '/srv', env: { A: '1', B: 'x=y ' } } })]);
    expect(absent(target, 'server-form')).toBe(true);
    expect(text(byTestId(target, 'servers-note'))).toContain('Server notes changed.');
    expect(document.activeElement).toBe(card(target, 'notes').querySelector('summary'));
  });

  it('saves what starts nothing anew at once, under a new name too', async () => {
    const { target, saved } = await screen([stdio(), stdio({ name: 'other' })]);
    await edit(target, 'notes');
    type(target, 'server-name', ' papers ');
    await save(target);
    // The program is the same, so nothing was asked.
    expect(saved()).toEqual([stdio({ name: 'papers' }), stdio({ name: 'other' })]);
    expect(document.activeElement?.id).toBe('tools-title');
  });

  it('keeps the other headers of an address, and drops a token that was cleared', async () => {
    const { target, saved } = await screen([remote()]);
    await edit(target, 'web');
    expect(byTestId<HTMLInputElement>(target, 'server-token').value).toBe('kept-token');
    type(target, 'server-token', '');
    type(target, 'server-url', 'wss://tools.example.com/ws');
    await save(target);
    expect(saved()[0]?.transport).toEqual({ kind: 'websocket', url: 'wss://tools.example.com/ws', headers: { 'X-Team': 'a' } });
    await edit(target, 'web');
    type(target, 'server-token', 'next');
    await save(target);
    expect(saved()[0]?.transport).toMatchObject({ headers: { 'X-Team': 'a', Authorization: 'Bearer next' } });
  });

  it('turns a program into an address, with no header it never had', async () => {
    const { target, saved } = await screen([stdio()]);
    await edit(target, 'notes');
    await press(byTestId(target, 'server-kind-http'));
    type(target, 'server-url', 'https://notes.example.com/mcp');
    await save(target);
    expect(saved()[0]?.transport).toEqual({ kind: 'http', url: 'https://notes.example.com/mcp', headers: {} });
  });

  it('shows the folder and the entries of a program, and can be left', async () => {
    const { target } = await screen([stdio({ transport: { kind: 'stdio', program: '/p', args: ['a', 'b'], cwd: '/srv', env: { A: '1' } } })]);
    await edit(target, 'notes');
    expect(byTestId<HTMLTextAreaElement>(target, 'server-args').value).toBe('a\nb');
    expect(byTestId<HTMLInputElement>(target, 'server-cwd').value).toBe('/srv');
    expect(byTestId<HTMLTextAreaElement>(target, 'server-env').value).toBe('A=1');
    await press(byTestId(target, 'server-cancel'));
    expect(absent(target, 'server-form')).toBe(true);
    expect(document.activeElement).toBe(byTestId(card(target, 'notes'), 'server-edit'));
  });

  it('says why the engine did not take it', async () => {
    const { target, backend } = await screen([remote()]);
    backend.setMcpConfig.mockRejectedValueOnce({ code: 'refused', message: 'The list could not be saved.' });
    await edit(target, 'web');
    await save(target);
    expect(text(byTestId(target, 'server-form-error'))).toContain('could not be saved');
    expect(absent(target, 'server-form')).toBe(false);
  });

  it('looks up a program typed by name alone, and fills it in only when accepted', async () => {
    const { target, backend } = await screen([stdio()]);
    await edit(target, 'notes');
    type(target, 'server-program', 'uvx');
    await settle();
    expect(text(byTestId(target, 'server-find'))).toContain('A name alone is not looked up');
    backend.findProgram.mockResolvedValueOnce('/usr/bin/uvx');
    await press(byTestId(target, 'server-find-it'));
    expect(text(byTestId(target, 'server-found'))).toContain('uvx was found here: /usr/bin/uvx');
    await press(byTestId(target, 'server-found-leave'));
    expect(byTestId<HTMLInputElement>(target, 'server-program').value).toBe('uvx');
    await press(byTestId(target, 'server-find-it'));
    expect(text(byTestId(target, 'server-not-found'))).toContain('No program named uvx');
    backend.findProgram.mockRejectedValueOnce({ code: 'failed', message: 'PATH could not be read.' });
    await press(byTestId(target, 'server-find-it'));
    expect(text(byTestId(target, 'server-find-failed'))).toContain('PATH could not be read.');
    backend.findProgram.mockResolvedValue('/usr/bin/uvx');
    await press(byTestId(target, 'server-find-it'));
    await press(byTestId(target, 'server-found-use'));
    expect(byTestId<HTMLInputElement>(target, 'server-program').value).toBe('/usr/bin/uvx');
    expect(absent(target, 'server-find')).toBe(true);
  });
});

describe('Signing in to a tool server', () => {
  const view = (over: Partial<ServerStatus['sign_in']>): ServerStatus['sign_in'] => ({ state: 'needed', stored: false, host: '', scopes: [], ...over });
  const asking = (over: Partial<ServerStatus['sign_in']> = {}): ServerStatus => serverStatus({ name: 'web', state: 'sign_in', tools: [], sign_in: view(over) });
  const open = remote({ transport: { kind: 'http', url: 'https://tools.example.com/mcp', headers: {} } });

  it('shows where the sign-in goes before the browser opens', async () => {
    const { target, backend } = await screen([open], [asking()]);
    await press(byTestId(target, 'sign-in'));
    expect(text(byTestId(target, 'sign-in-host'))).toContain('login.example.com');
    expect(text(byTestId(target, 'sign-in-other-host'))).toContain('tools.example.com');
    expect(absent(target, 'sign-in-apart')).toBe(true);
    expect(absent(target, 'sign-in-wider')).toBe(true);
    expect(backend.startSignIn).not.toHaveBeenCalled();
    await press(byTestId(target, 'sign-in-confirm-yes'));
    expect(backend.startSignIn).toHaveBeenCalledWith('web', null, null, false);
    await press(byTestId(target, 'sign-in'));
    await press(buttonByText(byTestId(target, 'sign-in-confirm'), 'Cancel'));
    expect(absent(target, 'sign-in-confirm')).toBe(true);
  });

  it('names every host that is apart, in words, and offers to go on only as a second choice', async () => {
    const { target, backend } = await screen([open], [asking()]);
    backend.prepareSignIn.mockResolvedValue(
      plan({
        apart: ['tokens.example.net', 'register.example.org'],
        other_hosts: [
          { role: 'tokens', host: 'tokens.example.net' },
          { role: 'registration', host: 'register.example.org' },
          { role: 'sign_out', host: 'out.example.org' },
          { role: 'issuer', host: 'accounts.example.com' },
        ],
        scopes: ['read', 'write'],
      }),
    );
    await press(byTestId(target, 'sign-in'));
    expect(text(byTestId(target, 'sign-in-apart'))).toContain('tokens.example.net and register.example.org');
    expect(text(byTestId(target, 'sign-in-confirm'))).toContain('Galamay asks for: read, write');
    expect([...byTestId(target, 'sign-in-hosts').querySelectorAll('li')].map(text)).toEqual([
      'Gives Galamay the access: tokens.example.net',
      'Registers Galamay: register.example.org',
      'Ends the sign-in: out.example.org',
      'The account service: accounts.example.com',
    ]);
    const yes = byTestId(target, 'sign-in-confirm-yes');
    expect(yes.textContent).toContain('Open the page anyway');
    expect(yes.className).toContain('btn-outline');
    await press(yes);
    expect(backend.startSignIn).toHaveBeenCalledWith('web', null, null, true);
  });

  it('takes the client ID a service that does not register programs gave', async () => {
    const { target, backend } = await screen([open], [asking()]);
    backend.prepareSignIn.mockResolvedValue(plan({ registers: false, resource_wider: 'https://api.example.com/all' }));
    await press(byTestId(target, 'sign-in'));
    expect(text(byTestId(target, 'sign-in-wider'))).toContain('all of https://api.example.com/all, not only');
    expect(text(byTestId(target, 'sign-in-register'))).toContain('http://127.0.0.1/signin/x');
    await press(byTestId(target, 'sign-in-confirm-yes'));
    expect(text(byTestId(card(target, 'web'), 'server-error'))).toContain('Type the client ID');
    type(target, 'sign-in-client-id', 'id1');
    type(target, 'sign-in-client-secret', 'sec');
    backend.startSignIn.mockRejectedValueOnce({ code: 'refused', message: 'The service said no.' });
    await press(byTestId(target, 'sign-in-confirm-yes'));
    expect(backend.startSignIn).toHaveBeenCalledWith('web', 'id1', 'sec', false);
    expect(text(byTestId(card(target, 'web'), 'server-error'))).toContain('The service said no.');
  });

  it('shows a resource that is no address as it is, and says when it cannot be prepared', async () => {
    const { target, backend } = await screen([open], [asking()]);
    backend.prepareSignIn.mockResolvedValueOnce(plan({ resource_wider: 'urn:all' }));
    await press(byTestId(target, 'sign-in'));
    expect(text(byTestId(target, 'sign-in-wider'))).toContain('all of urn:all,');
    await press(buttonByText(byTestId(target, 'sign-in-confirm'), 'Cancel'));
    backend.prepareSignIn.mockRejectedValueOnce({ code: 'refused', message: 'No sign-in was found.' });
    await press(byTestId(target, 'sign-in'));
    expect(text(byTestId(card(target, 'web'), 'server-error'))).toContain('No sign-in was found.');
  });

  it('waits for the browser and can be cancelled', async () => {
    const { target, backend } = await screen([open], [asking({ state: 'waiting', host: 'login.example.com' })]);
    expect(text(byTestId(target, 'sign-in-state'))).toContain('Waiting for the browser');
    await press(byTestId(target, 'sign-in-cancel'));
    expect(backend.cancelSignIn).toHaveBeenCalledWith('web');
    backend.cancelSignIn.mockRejectedValueOnce({ code: 'refused', message: 'Nothing was waiting.' });
    await press(byTestId(target, 'sign-in-cancel'));
    expect(text(byTestId(card(target, 'web'), 'server-error'))).toContain('Nothing was waiting.');
  });

  it('says why a sign-in failed', async () => {
    const { target } = await screen([open], [asking({ state: 'failed', error: 'The page was closed.' })]);
    expect(text(byTestId(target, 'sign-in-state'))).toBe('Sign-in failed: The page was closed.');
    const none = await screen([open], [asking({ state: 'failed' })]);
    expect(text(byTestId(none.target, 'sign-in-state'))).toContain('no reason was given');
  });

  it('says who is signed in, what is allowed, and signs out', async () => {
    const long = `accounts.google.com.${'a'.repeat(60)}.evil.example:8443`;
    const signedIn = serverStatus({ name: 'web', tools: [], sign_in: view({ state: 'signed_in', stored: true, host: long, scopes: ['read'] }) });
    const { target, backend } = await screen([open], [signedIn]);
    expect(text(byTestId(target, 'sign-in-state'))).toContain(long);
    expect(text(byTestId(target, 'sign-in-state'))).toContain('Allowed: read.');
    expect(absent(target, 'sign-in')).toBe(true);
    await press(byTestId(target, 'sign-out'));
    expect(backend.signOutServer).toHaveBeenCalledWith('web');
    expect(text(byTestId(target, 'servers-note'))).toContain('Signed out of web.');
    backend.signOutServer.mockResolvedValueOnce('The service could not be told.');
    await press(byTestId(target, 'sign-out'));
    expect(text(byTestId(target, 'servers-note'))).toContain('could not be told');
    backend.signOutServer.mockRejectedValueOnce({ code: 'refused', message: 'It could not be deleted.' });
    await press(byTestId(target, 'sign-out'));
    expect(text(byTestId(card(target, 'web'), 'server-error'))).toContain('could not be deleted');
  });

  it('names nothing that is allowed when nothing was said', async () => {
    const signedIn = serverStatus({ name: 'web', tools: [], sign_in: view({ state: 'signed_in', stored: true, host: 'login.example.com' }) });
    const { target } = await screen([open], [signedIn]);
    expect(text(byTestId(target, 'sign-in-state'))).toBe('Signed in at login.example.com.');
  });

  it('says nothing about a sign-in kept by a server that is off, and starts none', async () => {
    const off = serverStatus({ name: 'web', state: 'off', tools: [], sign_in: view({ state: 'needed', stored: true }) });
    const { target } = await screen([{ ...open, enabled: false }], [off]);
    expect(absent(target, 'sign-in')).toBe(true);
    expect(absent(target, 'sign-in-state')).toBe(true);
    expect(absent(target, 'sign-out')).toBe(false);
  });
});

describe('A sign-in header that is no Bearer token', () => {
  const basic = (name: string): ServerConfig => remote({ transport: { kind: 'http', url: 'https://tools.example.com/mcp', headers: { [name]: 'token abc', 'X-Team': 'a' } } });
  const headers = (saved: ServerConfig[]): Record<string, string> => (saved[0]?.transport as { headers: Record<string, string> }).headers;

  it('is said to be there, and kept by a save that changes nothing', async () => {
    for (const name of ['Authorization', 'authorization']) {
      const { target, saved, backend } = await screen([basic(name)]);
      await edit(target, 'web');
      expect(text(byTestId(target, 'server-other-auth'))).toContain('It is kept unless you type a token here or remove it.');
      expect(byTestId<HTMLInputElement>(target, 'server-token').value).toBe('');
      await save(target);
      expect(backend.setMcpConfig).toHaveBeenCalledTimes(1);
      expect(headers(saved())).toEqual({ Authorization: 'token abc', 'X-Team': 'a' });
      document.body.textContent = '';
    }
  });

  it('is replaced by a typed token, or removed when asked', async () => {
    const typed = await screen([basic('authorization')]);
    await edit(typed.target, 'web');
    type(typed.target, 'server-token', 'new');
    await save(typed.target);
    expect(headers(typed.saved())).toEqual({ Authorization: 'Bearer new', 'X-Team': 'a' });
    document.body.textContent = '';
    const removed = await screen([basic('Authorization')]);
    await edit(removed.target, 'web');
    await press(byTestId(removed.target, 'server-drop-auth'));
    await save(removed.target);
    expect(headers(removed.saved())).toEqual({ 'X-Team': 'a' });
  });

  it('a Bearer token is in the field under either spelling, and not spoken of', async () => {
    const { target } = await screen([remote({ transport: { kind: 'http', url: 'https://tools.example.com/mcp', headers: { authorization: 'Bearer low' } } })]);
    await edit(target, 'web');
    expect(byTestId<HTMLInputElement>(target, 'server-token').value).toBe('low');
    expect(absent(target, 'server-other-auth')).toBe(true);
  });

  it('counts as a token on the card, and a new one takes its place', async () => {
    const low = remote({ transport: { kind: 'http', url: 'https://tools.example.com/mcp', headers: { authorization: 'Bearer old' } } });
    const refused = serverStatus({ name: 'web', state: 'sign_in', tools: [], sign_in: { state: 'needed', stored: false, host: '', scopes: [] } });
    const { target, saved } = await screen([low], [refused]);
    type(target, 'ready-token', 'new');
    byTestId<HTMLFormElement>(target, 'server-new-token').dispatchEvent(new SubmitEvent('submit', { cancelable: true, bubbles: true }));
    await settle();
    expect(headers(saved())).toEqual({ Authorization: 'Bearer new' });
  });
});
