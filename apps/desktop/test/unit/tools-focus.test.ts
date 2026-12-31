// The keyboard on the Tools page: the focus stays on what was pressed while
// something is saved or looked for, goes somewhere sensible when that goes
// away, and Escape leaves whatever form is open. A browser moves the focus to
// the page when its control is disabled, so nothing that may hold it is.
import { afterEach, describe, expect, it } from 'vitest';
import ServersScreen from '../../src/screens/ServersScreen.svelte';
import type { McpConfig, ServerConfig, ServerStatus, ServerTool, SignInPlan } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, click, render, serverStatus, settle, snapshot, started, status, type FakeBackend } from './helpers.ts';

afterEach(() => {
  document.body.textContent = '';
});

const program = (over: Partial<ServerConfig> = {}): ServerConfig => ({
  name: 'notes',
  enabled: true,
  transport: { kind: 'stdio', program: '/opt/notes', args: [], env: {} },
  tools: {},
  call_secs: 120,
  rule: 'ask',
  ...over,
});
const remote = (headers: Record<string, string> = {}): ServerConfig => program({ name: 'web', transport: { kind: 'http', url: 'https://tools.example.com/mcp', headers } });

const tool = (over: Partial<ServerTool> = {}): ServerTool => ({
  name: 'search',
  call_name: 'mcp.notes.search',
  description: '',
  signature: 'search()',
  enabled: true,
  allow: false,
  read_only: false,
  destructive: false,
  says_destructive: false,
  ...over,
});

const refused = serverStatus({ name: 'web', state: 'sign_in', tools: [], sign_in: { state: 'needed', stored: false, host: '', scopes: [] } });

async function page(config: ServerConfig[] = [], states: ServerStatus[] = [], before?: (b: FakeBackend) => void) {
  const { app, backend } = await started(snapshot({ path_style: 'windows', status: status({ mode: 'manual' }) }));
  let held: McpConfig = { servers: config };
  backend.mcpConfig.mockImplementation(() => Promise.resolve(held));
  const keep = (c: McpConfig): Promise<void> => {
    held = c;
    return Promise.resolve();
  };
  backend.setMcpConfig.mockImplementation(keep);
  backend.mcpServers.mockResolvedValue(states);
  before?.(backend);
  const { target } = render(ServersScreen, { app });
  await settle();
  /** The next save waits until the returned function is called. */
  const hold = (): (() => Promise<void>) => {
    let go: () => Promise<void> = () => Promise.resolve();
    backend.setMcpConfig.mockImplementationOnce(
      (c) =>
        new Promise<void>((done) => {
          go = async () => {
            await keep(c);
            done();
            await settle();
          };
        }),
    );
    return () => go();
  };
  const fails = (): void => void backend.setMcpConfig.mockRejectedValueOnce({ code: 'refused', message: 'The list could not be saved.' });
  return { app, backend, target, hold, fails, saved: (): ServerConfig[] => held.servers };
}

const absent = (root: ParentNode, id: string): boolean => root.querySelector(`[data-testid="${id}"]`) === null;
const card = (root: ParentNode, name: string): HTMLElement => {
  const found = root.querySelector<HTMLElement>(`li.card[data-name="${name}"]`);
  if (!found) throw new Error(`no card ${name}`);
  return found;
};
const focused = (): Element | null => document.activeElement;

async function settled(): Promise<void> {
  await settle();
  await settle();
}

/** As a keyboard does it: the focus is there, then it is pressed. */
async function press(el: Element): Promise<void> {
  await settle();
  (el as HTMLElement).focus();
  click(el);
  await settled();
}

async function escape(el: Element, key = 'Escape'): Promise<void> {
  (el as HTMLElement).focus();
  el.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
  await settled();
}

function type(el: Element, value: string): void {
  (el as HTMLInputElement).value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

async function submit(form: Element): Promise<void> {
  await settle();
  form.dispatchEvent(new SubmitEvent('submit', { cancelable: true, bubbles: true }));
  await settled();
}

const disabled = (el: Element): boolean => (el as HTMLInputElement).disabled;
const busy = (el: Element): string | null => el.getAttribute('aria-disabled');

describe('While a change is saved', () => {
  it('the switch keeps the focus and takes no second press', async () => {
    const { target, backend, hold } = await page([program()], [serverStatus()]);
    const box = byTestId(card(target, 'notes'), 'server-switch');
    const go = hold();
    await press(box);
    expect([disabled(box), busy(box), focused() === box]).toEqual([false, 'true', true]);
    await press(box);
    expect(backend.setMcpConfig).toHaveBeenCalledTimes(1);
    await go();
    expect([busy(box), focused() === box]).toEqual(['false', true]);
  });

  it('nothing else on the card starts a second change', async () => {
    const low = remote({ Authorization: 'Bearer old' });
    const { target, backend, hold } = await page([program(), low], [serverStatus({ tools: [tool()] }), refused]);
    const notes = card(target, 'notes');
    const go = hold();
    await press(byTestId(notes, 'server-switch'));
    for (const id of ['server-rule-allow', 'server-rule-block', 'tool-enabled', 'tool-allow', 'server-edit', 'server-remove']) {
      const el = byTestId(notes, id);
      expect([id, disabled(el), busy(el)]).toEqual([id, false, 'true']);
      await press(el);
    }
    const form = byTestId(card(target, 'web'), 'server-new-token');
    type(byTestId(form, 'ready-token'), 'new');
    await submit(form);
    expect(backend.setMcpConfig).toHaveBeenCalledTimes(1);
    expect(absent(target, 'server-rule-confirm')).toBe(true);
    expect(absent(target, 'tool-allow-confirm')).toBe(true);
    expect(absent(target, 'server-form')).toBe(true);
    expect(absent(target, 'server-remove-confirm')).toBe(true);
    expect(byTestId<HTMLInputElement>(notes, 'tool-enabled').checked).toBe(true);
    await go();
  });

  it('the block box takes no second press where the mode asks nothing', async () => {
    const { target, app, backend, hold } = await page([program()], [serverStatus()]);
    app.status = status({ mode: 'bypass' });
    await settle();
    const go = hold();
    const box = byTestId(target, 'server-block');
    await press(box);
    await press(box);
    expect(backend.setMcpConfig).toHaveBeenCalledTimes(1);
    expect(focused()).toBe(box);
    await go();
  });
});

describe('Where the focus goes after a question or a button that goes', () => {
  it('to the switch after Try again', async () => {
    const { target, backend } = await page([program()], [serverStatus({ state: 'failed', tools: [] })]);
    backend.reconnectMcpServer.mockClear();
    const retry = byTestId(target, 'server-retry');
    await press(retry);
    expect(backend.reconnectMcpServer).toHaveBeenCalledWith('notes');
    expect(focused()).toBe(byTestId(target, 'server-switch'));
  });

  it('back to Remove when the server stays', async () => {
    const { target, fails } = await page([program()]);
    await press(byTestId(target, 'server-remove'));
    await press(buttonByText(byTestId(target, 'server-remove-confirm'), 'Cancel'));
    expect(focused()).toBe(byTestId(target, 'server-remove'));
    fails();
    await press(byTestId(target, 'server-remove'));
    await press(byTestId(target, 'server-remove-confirm-yes'));
    expect(focused()).toBe(byTestId(target, 'server-remove'));
    await press(buttonByText(byTestId(target, 'server-error'), 'Dismiss'));
    expect(focused()).toBe(byTestId(target, 'server-switch'));
  });

  it('back to the choice that asked, for a rule and for a tool', async () => {
    const { target } = await page([program()], [serverStatus({ tools: [tool({ name: 'other', call_name: 'mcp.notes.other' }), tool()] })]);
    for (const answer of ['Cancel', 'Allow in Auto mode']) {
      await press(byTestId(target, 'server-rule-allow'));
      await press(buttonByText(byTestId(target, 'server-rule-confirm'), answer));
      expect(focused()).toBe(byTestId(target, 'server-rule-allow'));
    }
    const second = (): HTMLElement => byTestId(allByTestId(target, 'server-tool')[1] as HTMLElement, 'tool-allow');
    for (const answer of ['Cancel', 'Allow without asking']) {
      await press(second());
      await press(buttonByText(byTestId(target, 'tool-allow-confirm'), answer));
      expect(focused()).toBe(second());
    }
  });

  it('to the token field when it cannot be saved, and to the switch when it is', async () => {
    const { target, fails } = await page([remote({ Authorization: 'Bearer old' })], [refused]);
    const form = byTestId(target, 'server-new-token');
    type(byTestId(form, 'ready-token'), 'new');
    fails();
    byTestId(form, 'server-token-save').focus();
    await submit(form);
    expect(focused()).toBe(byTestId(target, 'ready-token'));
    await submit(form);
    expect(focused()).toBe(byTestId(target, 'server-switch'));
  });

  it('into the token step, which keeps what was typed when the save is refused', async () => {
    const { target, backend, fails, hold } = await page();
    const github = card(target, 'github');
    await press(byTestId(github, 'server-switch'));
    const field = byTestId<HTMLInputElement>(github, 'ready-token');
    expect(focused()).toBe(field);
    type(field, 'keep-me');
    fails();
    await submit(byTestId(github, 'ready-token-form'));
    expect(field.value).toBe('keep-me');
    expect(focused()).toBe(field);
    const go = hold();
    await submit(byTestId(github, 'ready-token-form'));
    expect(busy(byTestId(github, 'ready-connect'))).toBe('true');
    await submit(byTestId(github, 'ready-token-form'));
    // The failed save and this one.
    expect(backend.setMcpConfig).toHaveBeenCalledTimes(2);
    await go();
    expect(absent(github, 'ready-token-form')).toBe(true);
    expect(focused()).toBe(byTestId(github, 'server-switch'));
  });

  it('stays on the question when a program cannot be added', async () => {
    const { target, fails } = await page([], [], (b) => void b.findProgram.mockResolvedValue('C:/uv/uvx.exe'));
    await press(byTestId(card(target, 'blender'), 'server-switch'));
    fails();
    await press(byTestId(target, 'ready-confirm-yes'));
    expect(focused()).toBe(byTestId(target, 'ready-confirm-yes'));
  });

  it('stays on the switch when what needs no step cannot be added', async () => {
    const { target, fails } = await page();
    fails();
    await press(byTestId(card(target, 'figma'), 'server-switch'));
    expect(focused()).toBe(byTestId(card(target, 'figma'), 'server-switch'));
  });

  it('stays on Look again while it looks, which takes one press at a time', async () => {
    const { target, backend } = await page();
    const box = byTestId(card(target, 'blender'), 'server-switch');
    await press(box);
    let found: (path: null) => void = () => undefined;
    backend.findProgram.mockImplementation(() => new Promise<null>((done) => (found = done)));
    const again = byTestId(target, 'ready-look-again');
    await press(again);
    await press(again);
    // A second look-up cannot be asked of the switch either.
    await press(box);
    expect([disabled(again), busy(again), busy(box)]).toEqual([false, 'true', 'true']);
    expect(backend.findProgram).toHaveBeenCalledTimes(2);
    found(null);
    await settled();
    expect(busy(again)).toBe('false');
  });

  it('to the heading of the page a row leads to', async () => {
    const { target, app } = await page();
    for (const [row, id] of [
      ['tools-skills', 'skills-title'],
      ['tools-roles', 'roles-title'],
    ] as const) {
      const heading = document.createElement('h2');
      heading.id = id;
      heading.scrollIntoView = () => undefined;
      document.body.append(heading);
      await press(byTestId(target, row));
      expect(app.screen).toBe('skills');
      expect(focused()).toBe(heading);
      heading.remove();
    }
  });

  it('to the page when its note is dismissed', async () => {
    const { target } = await page([program()]);
    await press(byTestId(target, 'server-switch'));
    await press(buttonByText(byTestId(target, 'servers-note'), 'Dismiss'));
    expect(focused()?.id).toBe('tools-title');
  });
});

describe('Where the focus goes in the box for adding another', () => {
  const read = async (target: ParentNode, text: string): Promise<void> => {
    type(byTestId(target, 'paste-text'), text);
    await settle();
    await submit(byTestId(target, 'paste-text').closest('form') as HTMLFormElement);
  };

  it('to the first value that is asked for, and Continue takes one press', async () => {
    const { target, backend } = await page();
    await read(target, 'npx <package>');
    expect(focused()).toBe(byTestId(target, 'paste-value'));
    type(byTestId(target, 'paste-value'), 'x');
    let found: (path: string) => void = () => undefined;
    backend.findProgram.mockImplementation(() => new Promise<string>((done) => (found = done)));
    const form = byTestId(target, 'paste-values');
    await submit(form);
    expect(busy(byTestId(form, 'paste-continue'))).toBe('true');
    await submit(form);
    expect(backend.findProgram).toHaveBeenCalledTimes(1);
    found('C:/n/npx.cmd');
    await settled();
    expect(focused()?.closest('[data-testid="paste-confirm"]')).not.toBeNull();
  });

  it('to the yes when the save is refused, and to the box when the error is dismissed', async () => {
    const { target, fails } = await page();
    await read(target, 'https://a.example/mcp');
    fails();
    await press(byTestId(target, 'paste-confirm-yes'));
    expect(focused()).toBe(byTestId(target, 'paste-confirm-yes'));
    await press(buttonByText(byTestId(target, 'paste-error'), 'Dismiss'));
    expect(focused()).toBe(byTestId(target, 'paste-text'));
  });

  it('is left by Escape, from the values form and from the question', async () => {
    const { target } = await page();
    await read(target, 'npx <package>');
    await escape(byTestId(target, 'paste-value'), 'a');
    expect(absent(target, 'paste-values')).toBe(false);
    await escape(byTestId(target, 'paste-value'));
    expect(absent(target, 'paste-values')).toBe(true);
    expect(focused()).toBe(byTestId(target, 'paste-text'));
    await read(target, 'https://a.example/mcp');
    // From elsewhere on the page it does nothing.
    await escape(byTestId(target, 'tools-skills'));
    expect(absent(target, 'paste-confirm')).toBe(false);
    await escape(byTestId(target, 'paste-text'));
    expect(absent(target, 'paste-confirm')).toBe(true);
    await read(target, 'https://a.example/mcp');
    await escape(buttonByText(byTestId(target, 'paste-confirm'), 'Cancel'));
    expect(absent(target, 'paste-confirm')).toBe(true);
    expect(focused()).toBe(byTestId(target, 'paste-text'));
    // With nothing open there is nothing to leave.
    await escape(byTestId(target, 'paste-text'));
    expect(focused()).toBe(byTestId(target, 'paste-text'));
  });
});

describe('Escape on a card', () => {
  it('leaves the token step, the install steps and a question, back to the switch', async () => {
    const { target, backend } = await page();
    const github = card(target, 'github');
    const box = byTestId(github, 'server-switch');
    await press(box);
    await escape(byTestId(github, 'ready-token'), 'Enter');
    await escape(card(target, 'blender').querySelector('summary') as Element);
    expect(absent(github, 'ready-token-form')).toBe(false);
    await escape(byTestId(github, 'ready-token'));
    expect(absent(github, 'ready-token-form')).toBe(true);
    expect(focused()).toBe(box);

    const blender = card(target, 'blender');
    await press(byTestId(blender, 'server-switch'));
    await escape(byTestId(blender, 'ready-look-again'));
    expect(absent(blender, 'ready-install')).toBe(true);
    expect(focused()).toBe(byTestId(blender, 'server-switch'));

    backend.findProgram.mockResolvedValue('C:/uv/uvx.exe');
    await press(byTestId(blender, 'server-switch'));
    await escape(byTestId(blender, 'server-switch'));
    expect(absent(blender, 'ready-confirm')).toBe(true);
    await press(byTestId(blender, 'server-switch'));
    await escape(buttonByText(byTestId(blender, 'ready-confirm'), 'Cancel'));
    expect(absent(blender, 'ready-confirm')).toBe(true);
    expect(focused()).toBe(byTestId(blender, 'server-switch'));
    // With nothing open there is nothing to leave.
    await escape(byTestId(blender, 'server-switch'));
    expect(focused()).toBe(byTestId(blender, 'server-switch'));
  });

  it('empties the box for a new token, which is not one to close', async () => {
    const { target } = await page([remote({ Authorization: 'Bearer old' })], [refused]);
    const form = byTestId(target, 'server-new-token');
    await submit(form);
    type(byTestId(form, 'ready-token'), 'half');
    await escape(byTestId(form, 'ready-token'));
    expect(byTestId<HTMLInputElement>(form, 'ready-token').value).toBe('');
    expect(absent(target, 'server-error')).toBe(true);
    expect(focused()).toBe(byTestId(target, 'server-switch'));
  });

  it('closes the fields of a server, the question about starting it first', async () => {
    const { target, backend, hold } = await page([program()]);
    await press(byTestId(target, 'server-edit'));
    await escape(byTestId(target, 'server-name'), 'Tab');
    await escape(byTestId(target, 'server-switch'));
    expect(absent(target, 'server-form')).toBe(false);
    await escape(byTestId(target, 'server-name'));
    expect(absent(target, 'server-form')).toBe(true);
    expect(focused()).toBe(byTestId(target, 'server-edit'));

    await press(byTestId(target, 'server-edit'));
    type(byTestId(target, 'server-program'), 'C:/opt/other.exe');
    await submit(byTestId(target, 'server-form'));
    await press(buttonByText(byTestId(target, 'server-start-confirm'), 'Cancel'));
    expect(focused()).toBe(byTestId(target, 'server-save'));
    await submit(byTestId(target, 'server-form'));
    await escape(byTestId(target, 'server-name'));
    expect(absent(target, 'server-start-confirm')).toBe(true);
    expect(absent(target, 'server-form')).toBe(false);
    expect(focused()).toBe(byTestId(target, 'server-save'));
    await submit(byTestId(target, 'server-form'));
    await escape(buttonByText(byTestId(target, 'server-start-confirm'), 'Cancel'));
    expect(absent(target, 'server-start-confirm')).toBe(true);
    expect(absent(target, 'server-form')).toBe(false);

    // While it is saved, neither Escape nor Save does anything.
    const go = hold();
    await submit(byTestId(target, 'server-form'));
    await press(byTestId(target, 'server-start-confirm-yes'));
    await submit(byTestId(target, 'server-form'));
    await escape(byTestId(target, 'server-name'));
    expect(absent(target, 'server-form')).toBe(false);
    expect(backend.setMcpConfig).toHaveBeenCalledTimes(1);
    await go();
  });
});

describe('The focus in the fields of a server', () => {
  it('stays with a save that is refused, and with a dismissed error', async () => {
    const { target, fails } = await page([remote()]);
    await press(byTestId(target, 'server-edit'));
    fails();
    byTestId(target, 'server-save').focus();
    await submit(byTestId(target, 'server-form'));
    expect(focused()).toBe(byTestId(target, 'server-save'));
    await press(buttonByText(byTestId(target, 'server-form-error'), 'Dismiss'));
    expect(focused()).toBe(byTestId(target, 'server-name'));
  });

  it('follows the look-up of a program named alone', async () => {
    const { target, backend } = await page([program()]);
    await press(byTestId(target, 'server-edit'));
    type(byTestId(target, 'server-program'), 'notes');
    await settle();
    let found: (path: string | null) => void = () => undefined;
    backend.findProgram.mockImplementation(() => new Promise<string | null>((done) => (found = done)));
    const find = byTestId(target, 'server-find-it');
    await press(find);
    await press(find);
    expect([disabled(find), busy(find), focused() === find]).toEqual([false, 'true', true]);
    expect(backend.findProgram).toHaveBeenCalledTimes(1);
    found(null);
    await settled();
    expect(focused()).toBe(byTestId(target, 'server-find-it'));
    backend.findProgram.mockRejectedValueOnce({ code: 'failed', message: 'PATH could not be read.' });
    await press(byTestId(target, 'server-find-it'));
    expect(focused()).toBe(byTestId(target, 'server-find-it'));
    backend.findProgram.mockResolvedValue('C:/n/notes.exe');
    await press(byTestId(target, 'server-find-it'));
    expect(focused()).toBe(byTestId(target, 'server-found-use'));
    await press(byTestId(target, 'server-found-leave'));
    expect(focused()).toBe(byTestId(target, 'server-find-it'));
    await press(byTestId(target, 'server-find-it'));
    await press(byTestId(target, 'server-found-use'));
    expect(focused()).toBe(byTestId(target, 'server-program'));
  });
});

describe('The focus around a sign-in', () => {
  const state = (s: 'needed' | 'waiting' | 'signed_in', stored = false): ServerStatus =>
    serverStatus({ name: 'web', state: s === 'signed_in' ? 'ready' : 'sign_in', tools: [], sign_in: { state: s, stored, host: 'login.example.com', scopes: [] } });

  it('goes back to Sign in after Cancel, to what comes next after the browser, and never to the page', async () => {
    const { target, app, backend } = await page([remote()], [state('needed')]);
    await press(byTestId(target, 'sign-in'));
    await press(buttonByText(byTestId(target, 'sign-in-confirm'), 'Cancel'));
    expect(focused()).toBe(byTestId(target, 'sign-in'));

    await press(byTestId(target, 'sign-in'));
    backend.mcpServers.mockResolvedValue([state('waiting')]);
    await press(byTestId(target, 'sign-in-confirm-yes'));
    app.servers = [state('waiting')];
    await settle();
    expect(focused()).not.toBe(document.body);

    // Each button says it is busy and takes no second press.
    let done: () => void = () => undefined;
    backend.cancelSignIn.mockImplementationOnce(() => new Promise<void>((r) => (done = r)));
    const cancel = byTestId(target, 'sign-in-cancel');
    await press(cancel);
    await press(cancel);
    expect([disabled(cancel), busy(cancel)]).toEqual([false, 'true']);
    expect(backend.cancelSignIn).toHaveBeenCalledTimes(1);
    // Signed in meanwhile: the block at the top goes, and the focus to the switch.
    backend.mcpServers.mockResolvedValue([serverStatus({ name: 'web' })]);
    done();
    await settled();
    expect(absent(target, 'sign-in-cancel')).toBe(true);
    expect(focused()).toBe(byTestId(target, 'server-switch'));
  });

  it('takes one press at a time, and goes to the switch when no button is left', async () => {
    const { target, backend } = await page([remote()], [state('signed_in', true)]);
    let out: (note: null) => void = () => undefined;
    backend.signOutServer.mockImplementationOnce(() => new Promise<null>((r) => (out = r)));
    const button = byTestId(target, 'sign-out');
    await press(button);
    await press(button);
    expect(backend.signOutServer).toHaveBeenCalledTimes(1);
    backend.mcpServers.mockResolvedValue([serverStatus({ name: 'web' })]);
    out(null);
    await settled();
    expect(focused()).toBe(byTestId(target, 'server-switch'));
  });

  it('prepares one sign-in at a time', async () => {
    const { target, backend } = await page([remote()], [state('needed')]);
    let plan: (p: SignInPlan) => void = () => undefined;
    backend.prepareSignIn.mockImplementationOnce(() => new Promise<SignInPlan>((r) => (plan = r)));
    const button = byTestId(target, 'sign-in');
    await press(button);
    await press(button);
    expect([disabled(button), busy(button)]).toEqual([false, 'true']);
    expect(backend.prepareSignIn).toHaveBeenCalledTimes(1);
    plan({ host: 'login.example.com', server_host: 'login.example.com', other_host: false, registers: true, client_id: '', redirect_address: 'http://127.0.0.1/x', scopes: [], other_hosts: [], apart: [], resource_wider: null });
    await settled();
    expect(absent(target, 'sign-in-confirm')).toBe(false);
  });
});
