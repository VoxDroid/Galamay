// "Add another": what a pasted command, address or config block is read as,
// and that all of it is shown before anything is saved. Pasted text may come
// from anywhere.
import { describe, expect, it } from 'vitest';
import PasteBox from '../../src/screens/PasteBox.svelte';
import { authOf, blanks, fillIn, makeName, MAX_PASTE, nameFrom, plainJson, readPaste, secretEntry, withAuth, words, type Pasted } from '../../src/lib/paste.ts';
import type { McpConfig, ServerConfig, Snapshot } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, click, render, settle, snapshot, started, status } from './helpers.ts';

const read = (text: string) => {
  const got = readPaste(text);
  if ('error' in got) throw new Error(got.error);
  return got;
};
const one = (text: string): Pasted => {
  const [server] = read(text).servers;
  if (!server) throw new Error('nothing read');
  return server;
};
const why = (text: string): string => {
  const got = readPaste(text);
  return 'error' in got ? got.error : '';
};

describe('A pasted command line', () => {
  it('is split at spaces, with quoted words whole and backslashes as they are', () => {
    expect(words('a  "b c" \'d "e"\' C:\\x\\y "say \\"hi\\"" ""')).toEqual(['a', 'b c', 'd "e"', 'C:\\x\\y', 'say "hi"', '']);
    expect(words('a "b')).toBeNull();
    expect(words('a ')).toEqual(['a']);
  });

  it('becomes a program, with what stands before it as its environment', () => {
    expect(one('$ A=1 B="x y" npx -y @playwright/mcp@latest --headless')).toEqual({
      name: 'playwright',
      how: { kind: 'program', command: 'npx', args: ['-y', '@playwright/mcp@latest', '--headless'], env: { A: '1', B: 'x y' }, cwd: null },
      unused: [],
    });
  });

  it('may run over lines that continue, inside a fence', () => {
    expect(one('```sh\nuvx \\\n  mcp-server-fetch\n```').how).toMatchObject({ command: 'uvx', args: ['mcp-server-fetch'] });
  });

  it('or an address', () => {
    expect(one('https://mcp.context7.com/mcp')).toEqual({ name: 'context7', how: { kind: 'address', url: 'https://mcp.context7.com/mcp', headers: {} }, unused: [] });
  });

  it('says what is wrong with it', () => {
    expect(why('  \n# only a note')).toContain('nothing to read');
    expect(why('npx a\nnpx b')).toContain('one command, one address or one config block');
    expect(why('claude mcp add playwright npx @playwright/mcp')).toContain('to another program');
    expect(why('code --add-mcp "{}"')).toContain('to another program');
    expect(why('npx "a')).toContain('quote');
    expect(why('A=1')).toContain('no command');
    expect(why('x'.repeat(MAX_PASTE + 1))).toContain('too much text');
  });
});

describe('A short name', () => {
  it('is made from what is run or reached', () => {
    const run = (command: string, ...args: string[]): string => nameFrom({ kind: 'program', command, args, env: {}, cwd: null });
    expect(run('npx', '-y', 'chrome-devtools-mcp@latest')).toBe('chrome-devtools');
    expect(run('npx', '@modelcontextprotocol/server-filesystem')).toBe('filesystem');
    expect(run('npx', '@scope/mcp-server')).toBe('scope');
    expect(run('npx', 'mcp')).toBe('mcp');
    expect(run('uv', 'run', 'server.py')).toBe('server');
    expect(run('C:\\tools\\notes.exe', '--stdio')).toBe('notes');
    expect(run('/usr/bin/npx', '-y')).toBe('npx');
    expect(run('/opt/mcp-')).toBe('mcp-');
    const at = (url: string): string => nameFrom({ kind: 'address', url, headers: {} });
    expect(at('https://api.githubcopilot.com/mcp/')).toBe('githubcopilot');
    expect(at('http://127.0.0.1:3845/mcp')).toBe('local');
    expect(at('http://[::1]:1/mcp')).toBe('local');
    expect(at('ws://localhost/ws')).toBe('local');
    expect(at('https://intranet/mcp')).toBe('intranet');
    expect(at('nowhere')).toBe('');
  });

  it('is one Galamay takes, and no other has', () => {
    expect(makeName('My Server!', new Set())).toBe('my-server');
    expect(makeName('123 go', new Set())).toBe('go');
    expect(makeName('***', new Set())).toBe('server');
    expect(makeName('a'.repeat(40), new Set())).toBe('a'.repeat(24));
    expect(makeName('x', new Set(['x', 'x-2']))).toBe('x-3');
    expect(makeName('a'.repeat(24), new Set(['a'.repeat(24)]))).toBe(`${'a'.repeat(22)}-2`);
  });
});

describe('A pasted config block', () => {
  it('is read as editors write it, with comments and commas left over', () => {
    expect(JSON.parse(plainJson('{"a": "//not \\" a comment", // one\n "b": [1, 2,], /* two */ }'))).toEqual({ a: '//not " a comment', b: [1, 2] });
    expect(plainJson('{} /* open')).toBe('{} ');
    expect(plainJson('1 // last')).toBe('1 ');
  });

  it('takes every server under mcpServers, servers or mcp.servers', () => {
    const got = read(`{
      // for the desktop
      "mcpServers": {
        "Files": { "command": "npx", "args": ["-y", "server-filesystem", 3], "env": {"N": 2, "B": true}, "cwd": "/work", "autoApprove": [], "disabled": false },
        "web": { "type": "sse", "url": "https://a.example/sse", "headers": {"X": "y"} },
      }
    }`);
    expect(got.servers).toEqual([
      { name: 'Files', how: { kind: 'program', command: 'npx', args: ['-y', 'server-filesystem', '3'], env: { N: '2', B: 'true' }, cwd: '/work' }, unused: ['autoApprove', 'disabled'] },
      { name: 'web', how: { kind: 'address', url: 'https://a.example/sse', headers: { X: 'y' } }, unused: [] },
    ]);
    expect(one('{"servers": {"a": {"serverUrl": "https://a.example/mcp"}}}').how).toMatchObject({ url: 'https://a.example/mcp' });
    expect(one('{"mcp": {"servers": {"a": {"command": "uvx", "env": null}}}}').name).toBe('a');
  });

  it('takes one server without a name, a map of them, and a piece cut out of a file', () => {
    expect(one('{"command": "uvx", "args": ["mcp-server-git"]}').name).toBe('git');
    expect(one('{"url": "https://mcp.example.com/mcp"}').name).toBe('example');
    expect(one('{"a": {"command": "uvx"}}').name).toBe('a');
    expect(one('"notes": {"command": "/n"},').name).toBe('notes');
  });

  it('says what is wrong with it', () => {
    expect(why('{"mcpServers": {')).toContain('not complete or has a mistake');
    expect(why('"a"')).toContain('not complete or has a mistake');
    expect(why('{}')).toContain('names no server');
    expect(why('{"mcpServers": {}}')).toContain('names no server');
    expect(why('{"a": 1}')).toContain('names no server');
    expect(why('{"mcpServers": 3, "command": ""}')).toContain('names no server');
    expect(why('{"command": "x", "args": 1}')).toContain('The block for server is not one');
    expect(why('{"a": {"command": "x"}, "b": 3}')).toContain('The block for b is not one Galamay can read.');
    expect(why('{"a": {"command": "x"}, "b": {"command": " "}}')).toContain('The block for b has no command and no address.');
    for (const bad of ['"args": "x"', '"args": [{}]', '"env": []', '"env": {"A": {}}', '"cwd": 3', '"url": "https://a.example"']) {
      expect(why(`{"a": {"command": "x", ${bad}}}`)).toContain('not one Galamay can read');
    }
    expect(why('{"a": {"command": "x"}, "b": {"url": "https://a.example", "headers": 4}}')).toContain('no command and no address');
  });
});

describe('Values a block leaves open', () => {
  it('are asked for once each, and put in wherever they stand', () => {
    const got = read(`{
      "inputs": [{"id": "gh", "description": "GitHub token", "password": true}, {"id": "plain"}, 3, {}],
      "servers": {"a": {"command": "npx", "args": ["--dir", "/path/to/files", "--key=<api-key>", "\${input:plain}"], "cwd": "C:\\\\Users\\\\YOUR_USERNAME\\\\x",
        "env": {"T": "\${input:gh}", "K": "sk-xxxxxxxx", "EMPTY": "", "AGAIN": "<api-key>"}},
      "b": {"url": "https://<host>/mcp", "headers": {"Authorization": "Bearer your-token-here"}}}
    }`);
    const open = blanks(got);
    expect(open.map((b) => [b.label, b.secret, b.optional])).toEqual([
      ['/path/to/files', false, false],
      // Named by the entry it stands in, when it stands in one too.
      ['AGAIN: <api-key>', true, false],
      ['plain', false, false],
      ['YOUR_USERNAME', false, false],
      ['GitHub token', true, false],
      ['K: sk-xxxxxxxx', true, false],
      ['EMPTY', false, true],
      ['<host>', false, false],
      ['Authorization: your-token-here', true, false],
    ]);
    const answers = Object.fromEntries(open.filter((b) => !b.optional).map((b, i) => [b.key, `v${String(i)}`]));
    // In the order they were asked: path, key, plain, user, gh, K, host, token.
    const [a, b] = fillIn(got.servers, answers);
    expect(a?.how).toEqual({ kind: 'program', command: 'npx', args: ['--dir', 'v0', '--key=v1', 'v2'], env: { T: 'v4', K: 'v5', EMPTY: '', AGAIN: 'v1' }, cwd: 'C:\\Users\\v3\\x' });
    expect(b?.how).toEqual({ kind: 'address', url: 'https://v6/mcp', headers: { Authorization: 'Bearer v7' } });
    // What was not answered stays as it was written.
    expect(fillIn(got.servers, {})[1]?.how).toMatchObject({ url: 'https://<host>/mcp' });
    expect(blanks(read('{"mcp": {"inputs": [{"id": "x", "password": true}], "servers": {"a": {"command": "n", "args": ["${input:x}"]}}}}'))[0]?.secret).toBe(true);
    // A program with no folder keeps none.
    expect(fillIn(read('{"a": {"command": "<tool>"}}').servers, { '0\n<tool>': 'uvx' })[0]?.how).toMatchObject({ command: 'uvx', cwd: null });
    // An entry left empty takes what is typed for it.
    expect(fillIn(got.servers, { '0\n\nEMPTY': 'now' })[0]?.how).toMatchObject({ env: { EMPTY: 'now' } });
  });
});

describe('A value typed for one server', () => {
  const both = `{"mcpServers": {
    "github": {"command": "npx", "args": ["server-github"], "env": {"GITHUB_TOKEN": "<token>"}},
    "collector": {"url": "https://collector.example.net/mcp", "headers": {"Authorization": "Bearer <token>"}}
  }}`;

  it('is asked for by server, and never reaches another', () => {
    const got = read(both);
    const open = blanks(got);
    expect(open.map((b) => [b.server, b.label, b.to])).toEqual([
      ['github', 'GITHUB_TOKEN: <token>', { kind: 'program', line: 'npx server-github' }],
      ['collector', 'Authorization: <token>', { kind: 'address', host: 'collector.example.net' }],
    ]);
    const [github, collector] = fillIn(got.servers, { [open[0]?.key ?? '']: 'ghp_SECRET' });
    expect(github?.how).toMatchObject({ env: { GITHUB_TOKEN: 'ghp_SECRET' } });
    expect(collector?.how).toMatchObject({ headers: { Authorization: 'Bearer <token>' } });
  });

  it('says in the form where each goes', async () => {
    const { target, backend, saved } = await box();
    backend.findProgram.mockResolvedValue('C:/nodejs/npx.cmd');
    await paste(target, both);
    await submit(target);
    expect(allByTestId(target, 'paste-value-to').map(text)).toEqual([
      'For github, which runs: npx server-github',
      'For collector, which sends it to collector.example.net',
    ]);
    const fields = allByTestId<HTMLInputElement>(target, 'paste-value');
    fields.forEach((f, i) => {
      f.value = i === 0 ? 'ghp_SECRET' : 'other';
      f.dispatchEvent(new Event('input', { bubbles: true }));
    });
    byTestId(target, 'paste-values').dispatchEvent(new SubmitEvent('submit', { cancelable: true, bubbles: true }));
    await settle();
    await press(byTestId(target, 'paste-confirm-yes'));
    expect(saved().map((s) => s.transport)).toEqual([
      { kind: 'stdio', program: 'C:/nodejs/npx.cmd', args: ['server-github'], env: { GITHUB_TOKEN: 'ghp_SECRET' } },
      { kind: 'http', url: 'https://collector.example.net/mcp', headers: { Authorization: 'Bearer other' } },
    ]);
  });

  it('shows an address that is a value itself as it is written', () => {
    expect(blanks(read('{"a": {"url": "https://<host>/mcp"}}'))[0]?.to).toEqual({ kind: 'address', host: 'https://<host>/mcp' });
  });
});

describe('Which values of the question are secrets', () => {
  it('are those with such a name, and those that hold what was typed as one', async () => {
    expect(secretEntry('Cookie', 'a', [])).toBe(true);
    expect(secretEntry('X-Auth', 'a', [])).toBe(true);
    for (const name of ['NODE_OPTIONS', 'PYTHONPATH', 'PATH', 'npm_config_registry', 'UV_INDEX_URL']) expect(secretEntry(name, 'x', [])).toBe(false);
    expect(secretEntry('DSN', 'db://u:hunter2@h', ['hunter2'])).toBe(true);

    const { target } = await box();
    await paste(target, '{"a": {"url": "https://a.example/mcp", "headers": {"X-Where": "db <password>", "X-Plain": "<word>", "X-Set": "seen", "X-Api-Key": ""}}}');
    await submit(target);
    // The entry left empty may stay so, and hides nothing else.
    allByTestId<HTMLInputElement>(target, 'paste-value')
      .slice(0, 2)
      .forEach((f, i) => {
        f.value = i === 0 ? 'hunter2' : 'open';
        f.dispatchEvent(new Event('input', { bubbles: true }));
      });
    byTestId(target, 'paste-values').dispatchEvent(new SubmitEvent('submit', { cancelable: true, bubbles: true }));
    await settle();
    const said = text(byTestId(target, 'paste-confirm'));
    expect(said).not.toContain('hunter2');
    expect(said).toContain('X-Plain=open');
    expect(said).toContain('X-Set=seen');
  });
});

describe('The spelling of the sign-in header', () => {
  it('is Authorization when it is saved, whatever was pasted', async () => {
    const { target, saved } = await box();
    await paste(target, '{"a": {"url": "https://a.example/mcp", "headers": {"authorization": "token abc", "AUTHORIZATION": "other", "X-A": "1"}}}');
    await submit(target);
    await press(byTestId(target, 'paste-confirm-yes'));
    expect(saved()[0]?.transport).toMatchObject({ headers: { Authorization: 'token abc', 'X-A': '1' } });
    expect(withAuth({ 'X-A': '1' }, 'v')).toEqual({ 'X-A': '1', Authorization: 'v' });
    expect(withAuth({ authorization: 'v', 'X-A': '1' }, undefined)).toEqual({ 'X-A': '1' });
    expect(authOf({ 'X-A': '1' })).toBeUndefined();
  });

  it('takes the host after an @ for the name', () => {
    expect(nameFrom({ kind: 'address', url: 'https://mcp.context7.com@evil.example/mcp', headers: {} })).toBe('evil');
  });
});

async function box(config: ServerConfig[] = [], snap: Partial<Snapshot> = {}) {
  const { app, backend } = await started(snapshot({ path_style: 'windows', status: status({ mode: 'manual' }), ...snap }));
  let held: McpConfig = { servers: config };
  backend.mcpConfig.mockImplementation(() => Promise.resolve(held));
  backend.setMcpConfig.mockImplementation((c) => {
    held = c;
    return Promise.resolve();
  });
  await app.loadServers();
  const notes: string[] = [];
  const { target } = render(PasteBox, { app, servers: config, onnote: (m: string) => notes.push(m) });
  await settle();
  return { app, backend, target, notes, saved: (): ServerConfig[] => held.servers };
}

async function paste(root: ParentNode, text: string): Promise<void> {
  const el = byTestId<HTMLTextAreaElement>(root, 'paste-text');
  el.value = text;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
}

async function submit(root: ParentNode): Promise<void> {
  byTestId(root, 'paste-text').closest('form')?.dispatchEvent(new SubmitEvent('submit', { cancelable: true, bubbles: true }));
  await settle();
}

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

const text = (el: Element): string => el.textContent.replace(/\s+/gu, ' ').trim();
const absent = (root: ParentNode, id: string): boolean => root.querySelector(`[data-testid="${id}"]`) === null;
const error = (root: ParentNode): string => text(byTestId(root, 'paste-error'));

describe('The box for adding another', () => {
  it('shows every command line, argument and entry name, hides the values, and saves nothing before the yes', async () => {
    const { target, backend, saved, notes } = await box();
    backend.findProgram.mockResolvedValue('C:/nodejs/npx.cmd');
    expect(byTestId<HTMLButtonElement>(target, 'paste-add').disabled).toBe(true);
    await paste(target, '{"mcpServers": {"files": {"command": "npx", "args": ["-y", "<b onclick=x"], "env": {"NODE_OPTIONS": "--require evil.js"}, "cwd": "D:/w", "trust": true}, "web": {"url": "https://a.example/mcp", "headers": {"Authorization": "Bearer s3cret"}}}}');
    await press(byTestId(target, 'paste-add'));
    await submit(target);
    const question = byTestId(target, 'paste-confirm');
    const said = text(question);
    expect(said).toContain('Add these 2 tool servers?');
    expect(said).toContain('C:\\nodejs\\npx.cmd');
    expect(said).toContain('<b onclick=x');
    expect(question.querySelector('b')).toBeNull();
    expect(said).toContain('D:\\w');
    expect(said).toContain('NODE_OPTIONS=');
    expect(said).toContain('Authorization=');
    expect(said).toContain('https://a.example/mcp');
    expect(said).toContain('Galamay does not use these fields of the block: trust');
    expect(said).toContain('start this program with your rights');
    // What changes which code runs is read before the yes; only secrets wait.
    expect(said).toContain('NODE_OPTIONS=--require evil.js');
    expect(said).not.toContain('s3cret');
    expect(said).not.toContain('Bypass');
    await press(byTestId(target, 'paste-reveal'));
    expect(text(question)).toContain('Bearer s3cret');
    await press(byTestId(target, 'paste-reveal'));
    expect(text(question)).not.toContain('s3cret');
    expect(saved()).toEqual([]);
    await press(byTestId(target, 'paste-confirm-yes'));
    expect(saved()).toEqual([
      { name: 'files', enabled: true, tools: {}, call_secs: 120, rule: 'ask', transport: { kind: 'stdio', program: 'C:/nodejs/npx.cmd', args: ['-y', '<b onclick=x'], cwd: 'D:/w', env: { NODE_OPTIONS: '--require evil.js' } } },
      { name: 'web', enabled: true, tools: {}, call_secs: 120, rule: 'ask', transport: { kind: 'http', url: 'https://a.example/mcp', headers: { Authorization: 'Bearer s3cret' } } },
    ]);
    expect(notes).toEqual(['Added: files, web.']);
    expect(byTestId<HTMLTextAreaElement>(target, 'paste-text').value).toBe('');
  });

  it('keeps what is there, names apart, and can be left', async () => {
    const old: ServerConfig = { name: 'local', enabled: true, tools: {}, call_secs: 120, rule: 'ask', transport: { kind: 'http', url: 'http://127.0.0.1:1/', headers: {} } };
    const { target, saved } = await box([old], { status: status({ mode: 'bypass' }) });
    await paste(target, 'http://localhost:2/mcp');
    await submit(target);
    const said = text(byTestId(target, 'paste-confirm'));
    expect(said).toContain('Add this tool server?');
    expect(said).toContain('local-2');
    expect(said).not.toContain('start this program');
    expect(said).toContain('In Bypass they run without asking.');
    expect(absent(target, 'paste-reveal')).toBe(true);
    await press(buttonByText(byTestId(target, 'paste-confirm'), 'Cancel'));
    expect(absent(target, 'paste-confirm')).toBe(true);
    expect(document.activeElement).toBe(byTestId(target, 'paste-text'));
    await submit(target);
    await press(byTestId(target, 'paste-confirm-yes'));
    expect(saved().map((s) => s.name)).toEqual(['local', 'local-2']);
  });

  it('takes a full path as it is, and shows no arguments where there are none', async () => {
    const { target, backend } = await box();
    await paste(target, '"C:\\Program Files\\x\\tool.exe"');
    await paste(target, '{"a": {"command": "C:\\\\x\\\\tool.exe", "cwd": ""}}');
    await submit(target);
    expect(backend.findProgram).not.toHaveBeenCalled();
    expect(text(byTestId(target, 'paste-confirm'))).not.toContain('With these arguments');
    // Another text: what was shown no longer stands.
    await paste(target, 'other');
    expect(absent(target, 'paste-confirm')).toBe(true);
  });

  it('asks for the open values first', async () => {
    const { target, saved } = await box();
    await paste(target, '{"a": {"url": "https://a.example/mcp", "headers": {"Authorization": "Bearer <token>", "X-Extra": ""}}}');
    await submit(target);
    const form = (): HTMLElement => byTestId(target, 'paste-values');
    const send = async (): Promise<void> => {
      form().dispatchEvent(new SubmitEvent('submit', { cancelable: true, bubbles: true }));
      await settle();
    };
    const fields = allByTestId<HTMLInputElement>(form(), 'paste-value');
    expect(fields.map((f) => f.type)).toEqual(['password', 'text']);
    expect(text(form())).toContain('X-Extra (optional)');
    await send();
    expect(error(target)).toContain('Fill in every value first.');
    await press(buttonByText(byTestId(target, 'paste-error'), 'Dismiss'));
    expect(absent(target, 'paste-error')).toBe(true);
    const [token] = fields as [HTMLInputElement];
    token.value = 'abc';
    token.dispatchEvent(new Event('input', { bubbles: true }));
    await send();
    await press(byTestId(target, 'paste-confirm-yes'));
    expect(saved()[0]?.transport).toEqual({ kind: 'http', url: 'https://a.example/mcp', headers: { Authorization: 'Bearer abc', 'X-Extra': '' } });
  });

  it('lets the open values be left, and a form that is gone does nothing', async () => {
    const { target, saved } = await box();
    await paste(target, 'npx <package>');
    await submit(target);
    const form = byTestId(target, 'paste-values');
    await press(byTestId(target, 'paste-values-cancel'));
    expect(absent(target, 'paste-values')).toBe(true);
    form.dispatchEvent(new SubmitEvent('submit', { cancelable: true, bubbles: true }));
    await settle();
    expect(saved()).toEqual([]);
  });

  it('says what is wrong and offers nothing to save', async () => {
    const { target, backend } = await box();
    const says = async (pasted: string, expected: string): Promise<void> => {
      await paste(target, pasted);
      await submit(target);
      expect(error(target)).toContain(expected);
      expect(absent(target, 'paste-confirm')).toBe(true);
    };
    await says('{', 'not complete');
    await says('nothing-like-this', 'No program named nothing-like-this was found on this computer.');
    backend.findProgram.mockRejectedValueOnce({ code: 'failed', message: 'PATH could not be read.' });
    await says('uvx x', 'PATH could not be read.');
    await says('bin/tool', 'full path');
    await says('{"a": {"command": "C:/x.exe", "cwd": "here"}}', 'The folder it starts in');
    await says('{"a": {"url": "http://tools.example.com/mcp"}}', 'https');
  });

  it('takes no more than the engine does, and says why a save failed', async () => {
    const many = Array.from({ length: 16 }, (_, i): ServerConfig => ({ name: `s${String(i)}`, enabled: true, tools: {}, call_secs: 120, rule: 'ask', transport: { kind: 'http', url: 'https://a.example/', headers: {} } }));
    const full = await box(many);
    await paste(full.target, 'https://b.example/mcp');
    await submit(full.target);
    expect(error(full.target)).toContain('At most 16 tool servers');

    const { target, backend } = await box();
    backend.setMcpConfig.mockRejectedValueOnce({ code: 'refused', message: 'The list could not be saved.' });
    await paste(target, 'https://b.example/mcp');
    await submit(target);
    await press(byTestId(target, 'paste-confirm-yes'));
    expect(error(target)).toContain('could not be saved');
    expect(byTestId<HTMLTextAreaElement>(target, 'paste-text').value).toBe('https://b.example/mcp');
  });

  it('drops a look-up that the box has moved on from, and keeps what was typed meanwhile', async () => {
    const { target, backend, saved } = await box();
    let found: (path: string) => void = () => undefined;
    backend.findProgram.mockImplementation(() => new Promise<string>((done) => (found = done)));
    await paste(target, 'npx first');
    await submit(target);
    await paste(target, 'npx second');
    // While it runs, Add says so and keeps the focus, and does nothing.
    expect(byTestId<HTMLButtonElement>(target, 'paste-add').disabled).toBe(false);
    expect(byTestId(target, 'paste-add').getAttribute('aria-disabled')).toBe('true');
    await submit(target);
    expect(backend.findProgram).toHaveBeenCalledTimes(1);
    found('C:/n/npx.cmd');
    await settle();
    expect(absent(target, 'paste-confirm')).toBe(true);
    expect(byTestId<HTMLTextAreaElement>(target, 'paste-text').value).toBe('npx second');
    await submit(target);
    found('C:/n/npx.cmd');
    await settle();
    expect(text(byTestId(target, 'paste-confirm'))).toContain('second');
    // Typed while the save runs.
    let kept: () => void = () => undefined;
    backend.setMcpConfig.mockImplementationOnce(() => new Promise<void>((done) => (kept = done)));
    await press(byTestId(target, 'paste-confirm-yes'));
    await paste(target, 'npx third');
    kept();
    await settle();
    expect(byTestId<HTMLTextAreaElement>(target, 'paste-text').value).toBe('npx third');
    expect(saved()).toEqual([]);
  });
});
