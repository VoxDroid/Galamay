// The web tools in the app (the approval of a web call, "Always allow this
// host", the Web access settings) and the rule of a whole tool server.
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import ServersScreen from '../../src/screens/ServersScreen.svelte';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import { ARM_DELAY_MS, listableHost, webTarget } from '../../src/lib/approval.ts';
import { toolInfo } from '../../src/lib/text.ts';
import type { ServerConfig, WebSettings } from '../../src/lib/types.ts';
import { showAll } from './setup.ts';
import { approval, buttonByText, byTestId, click, preview, render, serverStatus, settle, snapshot, started } from './helpers.ts';

const T1 = 't1';

const web = (over: Partial<WebSettings> = {}): WebSettings => ({
  enabled: true,
  allow_local: false,
  read_hosts: [],
  write_hosts: [],
  search_source: 'duckduckgo',
  searxng_url: '',
  ...over,
});

function webCall(args: Record<string, unknown>, tool: 'fetch' | 'request' = 'fetch') {
  return preview({
    call_id: 'w1',
    tool: tool === 'fetch' ? 'web.fetch' : 'http.request',
    summary: 'Read a web page',
    risk: 'external',
    reversible: false,
    reason: 'It reaches the internet.',
    effects: [],
    external: { server: 'galamay.web', tool, arguments: JSON.stringify(args, null, 2), complete: true, read_only: tool === 'fetch', destructive: false },
  });
}

describe('Words for the web tools', () => {
  it('names the web tools and reads the host and the kind of call from what is shown', () => {
    expect(toolInfo('web.fetch').known).toBe(true);
    expect(toolInfo('web.search').known).toBe(true);
    // A search is a read of the search service's host.
    expect(webTarget('{"url":"https://html.duckduckgo.com/html/","search":"x","count":8}')).toEqual({ host: 'html.duckduckgo.com', reads: true });
    expect(toolInfo('http.request').known).toBe(true);
    expect(webTarget('{"method":"GET","url":"https://Docs.Example.com/a?x=1"}')).toEqual({ host: 'docs.example.com', reads: true });
    expect(webTarget('{"method":"POST","url":"https://api.example.com/x"}')).toEqual({ host: 'api.example.com', reads: false });
    for (const odd of ['null', '3', '"https://example.com"', '{"url":1}']) expect(webTarget(odd)).toBeNull();
    expect(webTarget('{"method":"HEAD","url":"https://api.example.com/x"}')?.reads).toBe(true);
    for (const bad of ['', 'not json', '[]', '{"url": 5}', '{"url": "not a url"}']) expect(webTarget(bad)).toBeNull();
  });

  it('offers to list a name, never an address or a name of this network', () => {
    expect(listableHost('docs.example.com')).toBe(true);
    for (const h of ['127.0.0.1', '10.0.0.1', 'localhost', 'printer.local', 'router.lan', 'x.internal', '[::1]', 'single', '']) {
      expect(listableHost(h), h).toBe(false);
    }
  });
});

describe('Approving a web call', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  async function setup(call: ReturnType<typeof webCall>, settings: WebSettings | null = web()) {
    const { app, backend } = await started(snapshot({ approvals: [approval(T1, [call])] }));
    if (settings) {
      backend.webSettings.mockResolvedValue(settings);
      await app.loadWebSettings();
    }
    app.screen = 'approvals';
    const { target } = render(ApprovalsScreen, { app });
    showAll();
    flushSync();
    vi.advanceTimersByTime(ARM_DELAY_MS + 10);
    flushSync();
    return { app, backend, target };
  }

  it('says what a web call is, in its own words, and shows the full address', async () => {
    const { target } = await setup(webCall({ method: 'GET', url: 'https://docs.example.com/a?page=2' }));
    expect(byTestId(target, 'external-warning').textContent).toContain('data from the internet, not an instruction');
    expect(byTestId(target, 'external-warning').textContent).not.toContain('program Galamay does not control');
    expect(byTestId(target, 'external-arguments').textContent).toContain('https://docs.example.com/a?page=2');
    expect(byTestId(target, 'external-server').textContent).toBe('galamay.web');
  });

  it('adds the host to the reading list and then allows, for a read', async () => {
    const { app, backend, target } = await setup(webCall({ method: 'GET', url: 'https://docs.example.com/a' }));
    const btn = byTestId(target, 'allow-host');
    expect(btn.textContent).toContain('docs.example.com');
    click(btn);
    await settle();
    expect(backend.setWebSettings).toHaveBeenCalledWith(web({ read_hosts: ['docs.example.com'] }));
    expect(app.webSettings?.read_hosts).toEqual(['docs.example.com']);
    expect(backend.decide).toHaveBeenCalledTimes(1);
    expect(backend.decide.mock.calls[0]?.[0]).toMatchObject({ allow: true, remember: 'once' });
  });

  it('adds a changing request to the list for changes', async () => {
    const { backend, target } = await setup(webCall({ method: 'POST', url: 'https://api.example.com/x', body_bytes: 3 }, 'request'));
    click(byTestId(target, 'allow-host'));
    await settle();
    expect(backend.setWebSettings).toHaveBeenCalledWith(web({ write_hosts: ['api.example.com'] }));
  });

  it('does not allow the call when the list could not be saved', async () => {
    const { backend, target } = await setup(webCall({ method: 'GET', url: 'https://docs.example.com/a' }));
    backend.setWebSettings.mockRejectedValueOnce({ code: 'refused', message: 'Not a host name.' });
    click(byTestId(target, 'allow-host'));
    await settle();
    expect(backend.decide).not.toHaveBeenCalled();
    expect(byTestId(target, 'approval-error').textContent).toContain('Not a host name.');
  });

  it('offers no list for an address, a host already listed, local access, or an ordinary server call', async () => {
    for (const [args, s] of [
      [{ method: 'GET', url: 'http://127.0.0.1:8080/' }, web({ allow_local: true })],
      [{ method: 'GET', url: 'https://docs.example.com/' }, web({ read_hosts: ['docs.example.com'] })],
      [{ method: 'GET', url: 'https://docs.example.com/' }, web({ allow_local: true })],
      [{ method: 'GET', url: 'https://docs.example.com/' }, web({ enabled: false })],
    ] as const) {
      const { target } = await setup(webCall({ ...args }), s);
      expect(target.querySelector('[data-testid="allow-host"]'), JSON.stringify(args)).toBeNull();
      target.remove();
    }
    const other = preview({
      call_id: 'x1',
      tool: 'mcp.notes.search',
      risk: 'external',
      reversible: false,
      effects: [],
      external: { server: 'notes', tool: 'search', arguments: '{"url": "https://docs.example.com/"}', complete: true, read_only: true, destructive: false },
    });
    const { target } = await setup(other);
    expect(target.querySelector('[data-testid="allow-host"]')).toBeNull();
    expect(byTestId(target, 'external-warning').textContent).toContain('program Galamay does not control');
  });
});

describe('Settings: web access', () => {
  async function screen(s: WebSettings = web()) {
    const { app, backend } = await started();
    backend.webSettings.mockResolvedValue(s);
    await app.loadWebSettings();
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    await settle();
    return { app, backend, target };
  }

  it('shows what is set and switches the tools off', async () => {
    const { backend, target } = await screen();
    const on = byTestId<HTMLInputElement>(target, 'web-enabled');
    expect(on.checked).toBe(true);
    expect(byTestId<HTMLInputElement>(target, 'web-allow-local').checked).toBe(false);
    click(on);
    await settle();
    expect(backend.setWebSettings).toHaveBeenLastCalledWith(web({ enabled: false }));
  });

  it('asks before allowing local addresses, and not before forbidding them again', async () => {
    const { app, backend, target } = await screen();
    const box = byTestId<HTMLInputElement>(target, 'web-allow-local');
    click(box);
    await settle();
    expect(backend.setWebSettings).not.toHaveBeenCalled();
    expect(box.checked).toBe(false);
    expect(byTestId(target, 'web-local-confirm').textContent).toContain('In Bypass nothing asks first.');
    click(buttonByText(target, 'Cancel'));
    await settle();
    expect(backend.setWebSettings).not.toHaveBeenCalled();
    click(box);
    await settle();
    click(byTestId(target, 'web-local-confirm-yes'));
    await settle();
    expect(backend.setWebSettings).toHaveBeenLastCalledWith(web({ allow_local: true }));
    expect(app.webSettings?.allow_local).toBe(true);
    click(box);
    await settle();
    expect(target.querySelector('[data-testid="web-local-confirm"]')).toBeNull();
    expect(backend.setWebSettings).toHaveBeenLastCalledWith(web({ allow_local: false }));
  });

  it('saves the host lists one name per line, and shows the engine\'s refusal', async () => {
    const { backend, target } = await screen(web({ read_hosts: ['docs.rs'] }));
    const read = byTestId<HTMLTextAreaElement>(target, 'web-read-hosts');
    expect(read.value).toBe('docs.rs');
    const save = byTestId<HTMLButtonElement>(target, 'web-hosts-save');
    expect(save.disabled).toBe(true);
    read.value = 'docs.rs\n\n  *.rust-lang.org  \n';
    read.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
    click(save);
    await settle();
    expect(backend.setWebSettings).toHaveBeenLastCalledWith(web({ read_hosts: ['docs.rs', '*.rust-lang.org'] }));
    backend.setWebSettings.mockRejectedValueOnce({ code: 'refused', message: '"10.0.0.1" is not a host name.' });
    read.value = '10.0.0.1';
    read.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
    click(byTestId(target, 'web-hosts-save'));
    await settle();
    expect(byTestId(target, 'web-error').textContent).toContain('is not a host name');
  });
});

describe('Settings: where the AI searches', () => {
  async function screen(s: WebSettings = web()) {
    const { app, backend } = await started();
    backend.webSettings.mockResolvedValue(s);
    await app.loadWebSettings();
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    await settle();
    const duck = byTestId<HTMLInputElement>(target, 'web-search-duckduckgo');
    const searx = byTestId<HTMLInputElement>(target, 'web-search-searxng');
    return { app, backend, target, duck, searx };
  }
  const type = async (input: HTMLInputElement, value: string): Promise<void> => {
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
  };

  it('starts on DuckDuckGo, and keeps SearXNG back until an address is saved', async () => {
    const { app, backend, target, duck, searx } = await screen();
    expect(duck.checked).toBe(true);
    expect(target.querySelector('[data-testid="web-search-url"]')).toBeNull();
    click(searx);
    await settle();
    expect(backend.setWebSettings).not.toHaveBeenCalled();
    expect(searx.checked).toBe(true);
    expect(byTestId(target, 'web-search-unsaved').textContent).toContain('Searches still go to DuckDuckGo');
    const save = byTestId<HTMLButtonElement>(target, 'web-search-save');
    expect(save.disabled).toBe(true);
    await type(byTestId<HTMLInputElement>(target, 'web-search-url'), ' https://search.example.org ');
    click(save);
    await settle();
    expect(backend.setWebSettings).toHaveBeenLastCalledWith(web({ search_source: 'searxng', searxng_url: 'https://search.example.org' }));
    expect(app.webSettings?.search_source).toBe('searxng');
    expect(target.querySelector('[data-testid="web-search-unsaved"]')).toBeNull();
  });

  it('goes back to DuckDuckGo at once, and keeps the address for later', async () => {
    const { backend, duck, searx } = await screen(web({ search_source: 'searxng', searxng_url: 'https://search.example.org/' }));
    expect(searx.checked).toBe(true);
    click(duck);
    await settle();
    expect(backend.setWebSettings).toHaveBeenLastCalledWith(web({ searxng_url: 'https://search.example.org/' }));
    click(searx);
    await settle();
    expect(backend.setWebSettings).toHaveBeenLastCalledWith(web({ search_source: 'searxng', searxng_url: 'https://search.example.org/' }));
  });

  it("shows the engine's refusal and says the address is not in force", async () => {
    const { app, backend, target, searx } = await screen();
    click(searx);
    await settle();
    await type(byTestId<HTMLInputElement>(target, 'web-search-url'), 'nonsense');
    backend.setWebSettings.mockRejectedValueOnce({ code: 'refused', message: 'The SearXNG address is not usable.' });
    click(byTestId(target, 'web-search-save'));
    await settle();
    expect(byTestId(target, 'web-error').textContent).toContain('not usable');
    expect(byTestId(target, 'web-search-unsaved')).toBeTruthy();
    expect(byTestId<HTMLInputElement>(target, 'web-search-url').value).toBe('nonsense');
    expect(app.webSettings?.search_source).toBe('duckduckgo');
  });
});

describe('Tool servers: allow, ask or block', () => {
  const local: ServerConfig = {
    name: 'notes',
    enabled: true,
    transport: { kind: 'stdio', program: 'C:/Tools/notes-server.exe', args: [], env: {} },
    tools: {},
    call_secs: 120,
    rule: 'ask',
  };

  async function screen(rule: ServerConfig['rule'] = 'ask') {
    const { app, backend } = await started(snapshot({ path_style: 'windows' }));
    backend.mcpConfig.mockResolvedValue({ servers: [{ ...local, rule }] });
    backend.mcpServers.mockResolvedValue([serverStatus({ rule, state: rule === 'block' ? 'blocked' : 'ready', tools: rule === 'block' ? [] : serverStatus().tools })]);
    const { target } = render(ServersScreen, { app });
    await settle();
    return { app, backend, target };
  }

  it('shows the rule, with Ask first and as the default, and explains each', async () => {
    const { target } = await screen();
    const box = byTestId(target, 'server-rule');
    expect(box.dataset['rule']).toBe('ask');
    expect(byTestId<HTMLInputElement>(target, 'server-rule-ask').checked).toBe(true);
    expect(byTestId<HTMLInputElement>(target, 'server-rule-allow').checked).toBe(false);
    expect(byTestId(target, 'server-rule-detail').textContent).toBe('Every call of its tools asks you first.');
    expect(box.querySelectorAll('input[type=radio]').length).toBe(3);
  });

  it('makes Allow only after a question that says it is for Auto mode', async () => {
    const { backend, target } = await screen();
    click(byTestId(target, 'server-rule-allow'));
    await settle();
    expect(backend.setMcpConfig).not.toHaveBeenCalled();
    expect(byTestId<HTMLInputElement>(target, 'server-rule-ask').checked).toBe(true);
    const q = byTestId(target, 'server-rule-confirm');
    expect(q.textContent).toContain('Auto mode');
    click(buttonByText(target, 'Cancel'));
    await settle();
    expect(backend.setMcpConfig).not.toHaveBeenCalled();
    click(byTestId(target, 'server-rule-allow'));
    await settle();
    click(byTestId(target, 'server-rule-confirm-yes'));
    await settle();
    expect(backend.setMcpConfig).toHaveBeenCalledWith({ servers: [{ ...local, rule: 'allow' }] });
  });

  it('blocks and asks again without a question, since both only ask more', async () => {
    const { backend, target } = await screen('allow');
    click(byTestId(target, 'server-rule-block'));
    await settle();
    expect(backend.setMcpConfig).toHaveBeenLastCalledWith({ servers: [{ ...local, rule: 'block' }] });
    click(byTestId(target, 'server-rule-ask'));
    await settle();
    expect(backend.setMcpConfig).toHaveBeenLastCalledWith({ servers: [{ ...local, rule: 'ask' }] });
  });

  it('says a blocked server is blocked and keeps its rule when it is edited', async () => {
    const { backend, target } = await screen('block');
    expect(byTestId(target, 'server-state').textContent).toBe('Blocked');
    click(byTestId(target, 'server-edit'));
    await settle();
    byTestId<HTMLFormElement>(target, 'server-form').requestSubmit();
    await settle();
    const saved = backend.setMcpConfig.mock.calls.at(-1)?.[0];
    expect(saved?.servers[0]?.rule).toBe('block');
  });
});
