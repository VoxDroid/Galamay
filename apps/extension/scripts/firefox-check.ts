/**
 * The extension in a real Firefox: `node scripts/firefox-check.ts`.
 *
 * Starts the installed Firefox (or the one FIREFOX names) without a window,
 * with a new profile that is deleted afterwards, installs the development
 * build in it and goes the whole way once against the fake engine and the
 * mock chat: install, pair, a chat that reports itself, the instructions, a
 * call, the approval in the side panel's page, and the result back in the
 * chat, also after a wait in which Firefox stops the idle background page.
 *
 * Firefox is driven over WebDriver BiDi, which it speaks itself; Playwright's
 * Firefox is a changed one and loads no extensions.
 */
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import path from 'node:path';
import { WebSocket } from 'ws';
import { FakeEngine } from '../test/e2e/fake-engine.ts';
import { startMockChat } from '../test/mock-chat/server.ts';
import { tempDir } from '../test/run-root.ts';
import { MOCK_CHAT_ORIGIN } from '../src/providers/mock.ts';
import { FIREFOX_ID } from '../src/manifest.ts';
import { buildExtension } from './build.ts';

const INSTRUCTIONS = '[galamay instructions]\nYou can use tools. Tools: fs.list(path: path)\n[/galamay instructions]';

const UUID = '6f0c1c52-3c1e-4b8e-9d0e-2a5a6f1b7c11';
const ORIGIN = `moz-extension://${UUID}`;
const WAIT_MS = 20_000;

function firefoxPath(): string {
  const named = process.env['FIREFOX'];
  const places = named
    ? [named]
    : ['C:/Program Files/Mozilla Firefox/firefox.exe', '/usr/bin/firefox', '/Applications/Firefox.app/Contents/MacOS/firefox'];
  const found = places.find((p) => existsSync(p));
  if (!found) throw new Error('No Firefox found. Name it in the variable FIREFOX.');
  return found;
}

async function freePort(): Promise<number> {
  return await new Promise((resolve, reject) => {
    const s = createServer();
    s.once('error', reject);
    s.listen(0, '127.0.0.1', () => {
      const a = s.address();
      s.close(() => resolve(typeof a === 'object' && a ? a.port : 0));
    });
  });
}

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

async function until<T>(what: string, get: () => Promise<T | null | undefined | false>): Promise<T> {
  const end = Date.now() + WAIT_MS;
  let last = '';
  for (;;) {
    try {
      const v = await get();
      if (v) return v;
    } catch (e) {
      last = e instanceof Error ? ` (${e.message})` : '';
    }
    if (Date.now() > end) throw new Error(`timed out: ${what}${last}`);
    await sleep(150);
  }
}

/** The few BiDi commands this needs. */
class Bidi {
  private readonly ws: WebSocket;
  private id = 0;
  private readonly open = new Map<number, { method: string; ok: (v: Record<string, unknown>) => void; no: (e: Error) => void }>();

  private constructor(ws: WebSocket) {
    this.ws = ws;
    ws.on('message', (raw) => {
      const m = JSON.parse((raw as Buffer).toString()) as { id?: number; type: string; result?: Record<string, unknown>; error?: string; message?: string };
      const w = m.id === undefined ? undefined : this.open.get(m.id);
      if (!w || m.id === undefined) return;
      this.open.delete(m.id);
      if (m.type === 'success') w.ok(m.result ?? {});
      else w.no(new Error(`${w.method}: ${m.error ?? "error"}: ${m.message ?? ""}`));
    });
  }

  static async connect(port: number): Promise<Bidi> {
    const ws = await until('Firefox answers', async () => {
      const s = new WebSocket(`ws://127.0.0.1:${port}/session`);
      return await new Promise<WebSocket | null>((r) => {
        s.once('open', () => r(s));
        s.once('error', () => r(null));
      });
    });
    const b = new Bidi(ws);
    await b.send('session.new', { capabilities: {} });
    return b;
  }

  async send(method: string, params: Record<string, unknown>): Promise<Record<string, unknown>> {
    const id = ++this.id;
    return await new Promise((ok, no) => {
      this.open.set(id, { method, ok, no });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  close(): void {
    this.ws.close();
  }
}

class Tab {
  private readonly b: Bidi;
  readonly context: string;
  /** The address of an extension page: BiDi sends no real mouse and keys there, so those are made in the page. */
  private readonly own: string | null;

  constructor(b: Bidi, context: string, own: string | null = null) {
    this.b = b;
    this.context = context;
    this.own = own;
  }

  /** Runs a line in Firefox's own window. */
  private static async inWindow(b: Bidi, expression: string): Promise<void> {
    const windows = (await b.send('browsingContext.getTree', { 'moz:scope': 'chrome' }))['contexts'] as { context: string }[];
    const r = await b.send('script.evaluate', { expression: `${expression}; 1`, target: { context: windows[0]?.context }, awaitPromise: false });
    if (r['type'] !== 'success') throw new Error(JSON.stringify(r).slice(0, 300));
  }

  static async open(b: Bidi, url: string): Promise<Tab> {
    if (!url.startsWith('moz-extension:')) {
      const r = await b.send('browsingContext.create', { type: 'tab' });
      const t = new Tab(b, r['context'] as string);
      await b.send('browsingContext.navigate', { context: t.context, url, wait: 'complete' });
      return t;
    }
    // BiDi opens no extension page itself; Firefox's own window does.
    const known = new Set((await Tab.tree(b)).map((c) => c.context));
    await Tab.inWindow(b, `gBrowser.selectedTab = gBrowser.addTrustedTab(${JSON.stringify(url)})`);
    const made = await until(`${url} opens`, async () => (await Tab.tree(b)).find((c) => !known.has(c.context) && c.url.startsWith(url)));
    const t = new Tab(b, made.context, url);
    await until('the page is loaded', async () => t.eval('document.readyState === "complete"'));
    return t;
  }

  static async tree(b: Bidi): Promise<{ context: string; url: string }[]> {
    return (await b.send('browsingContext.getTree', { maxDepth: 0 }))['contexts'] as { context: string; url: string }[];
  }

  /** The value of an expression in the page. */
  async eval<T>(expression: string): Promise<T> {
    const r = await this.b.send('script.evaluate', {
      expression: `(async () => JSON.stringify(await (${expression})) ?? 'null')()`,
      target: { context: this.context },
      awaitPromise: true,
      userActivation: true,
    });
    const result = r['result'] as { value?: string } | undefined;
    if (r['type'] !== 'success' || result?.value === undefined) throw new Error(JSON.stringify(r['exceptionDetails'] ?? r).slice(0, 300));
    return JSON.parse(result.value) as T;
  }

  async text(testId: string): Promise<string | null> {
    return await this.eval(`document.querySelector('[data-testid="${testId}"]')?.textContent ?? null`);
  }

  async attribute(testId: string, name: string): Promise<string | null> {
    return await this.eval(`document.querySelector('[data-testid="${testId}"]')?.getAttribute('${name}') ?? null`);
  }

  async front(): Promise<void> {
    if (this.own === null) await this.b.send('browsingContext.activate', { context: this.context });
    else await Tab.inWindow(this.b, `gBrowser.selectedTab = gBrowser.tabs.find((t) => t.linkedBrowser.currentURI.spec === ${JSON.stringify(this.own)})`);
  }

  /** A real click in the middle of the element. */
  async click(selector: string): Promise<void> {
    await this.front();
    if (this.own !== null) {
      await until(`${selector} is there`, async () =>
        this.eval(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e || e.disabled) return false; e.focus(); e.click(); return true; })()`),
      );
      return;
    }
    const at = await until(`${selector} is there`, async () =>
      this.eval<{ x: number; y: number } | null>(
        `(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e || e.disabled) return null; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return { x: Math.round(r.x + r.width / 2), y: Math.round(r.y + r.height / 2) }; })()`,
      ),
    );
    await this.b.send('input.performActions', {
      context: this.context,
      actions: [
        {
          type: 'pointer',
          id: 'mouse',
          actions: [
            { type: 'pointerMove', ...at },
            { type: 'pointerDown', button: 0 },
            { type: 'pointerUp', button: 0 },
          ],
        },
      ],
    });
  }

  async type(text: string): Promise<void> {
    if (this.own !== null) {
      await this.eval(`(() => { const e = document.activeElement; e.value = ${JSON.stringify(text)}; e.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      return;
    }
    const actions = Array.from(text).flatMap((value) => [
      { type: 'keyDown', value },
      { type: 'keyUp', value },
    ]);
    await this.b.send('input.performActions', { context: this.context, actions: [{ type: 'key', id: 'keys', actions }] });
  }
}

let failed = false;
async function step(name: string, run: () => Promise<void>): Promise<void> {
  if (failed) return;
  const began = Date.now();
  try {
    await run();
    console.log(`  ok  ${name} (${((Date.now() - began) / 1000).toFixed(1)} s)`);
  } catch (e) {
    failed = true;
    console.log(`  not ok  ${name}\n      ${e instanceof Error ? e.message : String(e)}`);
  }
}

const dist = await buildExtension('development', undefined, 'firefox');
// Firefox takes no port in a match pattern; only the mock chat's has one.
const manifestFile = path.join(dist, 'manifest.json');
writeFileSync(manifestFile, readFileSync(manifestFile, 'utf8').replace(/http:\/\/127\.0\.0\.1:\d+\/\*/g, 'http://127.0.0.1/*'));
const mock = await startMockChat();
FakeEngine.extensionOrigin = ORIGIN;
const engine = new FakeEngine();
await engine.start();
const { dir, cleanup } = tempDir('firefox');
writeFileSync(
  path.join(dir, 'user.js'),
  Object.entries({
    'extensions.webextensions.uuids': JSON.stringify({ [FIREFOX_ID]: UUID }),
    'browser.shell.checkDefaultBrowser': false,
    'datareporting.policy.dataSubmissionEnabled': false,
    'toolkit.telemetry.enabled': false,
    'app.update.enabled': false,
    'app.update.disabledForTesting': true,
    'xpinstall.signatures.required': false,
  })
    .map(([k, v]) => `user_pref(${JSON.stringify(k)}, ${JSON.stringify(v)});\n`)
    .join(''),
);
const port = await freePort();
let firefox: ChildProcess | null = null;
let b: Bidi | null = null;
try {
  firefox = spawn(firefoxPath(), ['--headless', '--no-remote', '--wait-for-browser', '--profile', dir, '--remote-debugging-port', String(port)], {
    stdio: 'ignore',
    // Lets this check open the extension's own pages. Only in the Firefox it starts, with its own profile.
    env: { ...process.env, MOZ_REMOTE_ALLOW_SYSTEM_ACCESS: '1' },
  });
  const bidi = (b = await Bidi.connect(port));
  let chat: Tab;
  let panel: Tab;
  let tab = 0;
  await step('installs', async () => {
    const r = await bidi.send('webExtension.install', { extensionData: { type: 'path', path: dist } });
    if (r['extension'] !== FIREFOX_ID) throw new Error(`installed as ${String(r['extension'])}`);
  });
  await step('pairs on its own page', async () => {
    const code = engine.openPairing();
    const page = await Tab.open(bidi, `${ORIGIN}/pair/index.html`);
    await page.click('[data-testid="pair-code"]');
    // The sixth digit sends the code.
    await page.type(code);
    await until('paired', async () => (await page.attribute('pair-result', 'data-ok')) === 'true');
    await engine.waitSession();
    const info = await engine.waitFor('client_info');
    if (!/firefox/i.test(info.browser)) throw new Error(`names itself ${info.browser}`);
  });
  await step('may use the chat site, and says so', async () => {
    panel = await Tab.open(bidi, `${ORIGIN}/sidepanel/index.html`);
    await until('the panel is connected', async () => (await panel.attribute('sidepanel', 'data-link')) === 'connected');
    const missing = await panel.eval<boolean>(`chrome.permissions.contains({ origins: chrome.runtime.getManifest().host_permissions }).then((x) => !x)`);
    if (missing) throw new Error('the sites were not allowed at install');
    await panel.click('[data-testid="open-settings"]');
    await panel.click('[data-testid="mode-every"]');
    await until('every chat', async () => (await panel.attribute('switches', 'data-mode')) === 'every');
  });
  await step('reports an open chat and puts the instructions in front of the first message', async () => {
    engine.autoInstructions = INSTRUCTIONS;
    chat = await Tab.open(bidi, `${MOCK_CHAT_ORIGIN}/`);
    tab = (await engine.waitFor('chat_ready')).tab;
    await sleep(500);
    await chat.click('#composer');
    await chat.type('Please list the project folder.');
    await chat.type('\uE007');
    const said = await engine.waitFor('user_message');
    if (!said.text.includes('list the project folder')) throw new Error(said.text.slice(0, 80));
    await until('the instructions in the chat', async () => (await chat.eval<string>('document.body.textContent')).includes('[galamay instructions]'));
  });
  await step('shows a request in the panel and sends the answer', async () => {
    panel = await Tab.open(bidi, `${ORIGIN}/sidepanel/index.html?tab=${String(tab)}`);
    const call = { call_id: 'c1', tool: 'fs.mkdir', summary: 'Create the folder /home/me/new', risk: 'write', reversible: true, reason: 'Changes need your approval.', effects: [{ op: 'mkdir', path: '/home/me/new' }] };
    engine.send({ type: 'task_state', tab, task: 'f1', state: 'waiting_approval' });
    engine.send({ type: 'cards', tab, task: 'f1', cards: [{ id: 'f1:1:c1', call_id: 'c1', tool: 'fs.mkdir', summary: call.summary, status: 'needs_approval', reversible: true }] });
    engine.send({ type: 'approval', tab, task: 'f1', calls: [call] });
    await panel.front();
    await until('the request', async () => (await panel.attribute('approval-call', 'data-testid')) !== null);
    await panel.eval(`document.querySelector('[data-testid="approval-call"] .end')?.scrollIntoView({ block: 'center' })`);
    await until('the buttons unlock', async () => panel.eval(`document.querySelector('[data-testid="locked-hint"]') === null && document.querySelector('[data-testid="approval"] button:not(:disabled)') !== null`));
    await sleep(900);
    await panel.click('[data-testid="allow-call"], [data-testid="allow-all"]');
    const d = await engine.waitFor('decision');
    if (!d.allow) throw new Error('the answer was not an allow');
  });
  await step('types a result into the chat and sends it', async () => {
    engine.send({ type: 'task_state', tab, task: 'f1', state: 'running' });
    engine.send({ type: 'send_text', tab, task: 'f1', seq: 1, text: '[galamay results]\nc1 ok\n[/galamay results]' });
    const sent = await engine.waitFor('delivery', () => true, WAIT_MS);
    if (!sent.ok) throw new Error(`not sent: ${JSON.stringify(sent)}`);
  });
  await step('a result reaches the chat after 75 seconds in which nothing happened', async () => {
    engine.send({ type: 'task_state', tab, task: 'f1', state: 'running' });
    const began = Date.now();
    let down = 0;
    let downs = 0;
    let was = true;
    while (Date.now() - began < 75_000) {
      await sleep(250);
      const now = engine.connected;
      if (!now) down += 250;
      if (was && !now) downs += 1;
      was = now;
    }
    console.log(`      the link was down ${String(down)} ms in all, ${String(downs)} times`);
    await until('the link is up', () => Promise.resolve(engine.connected));
    const before = engine.mark();
    engine.send({ type: 'send_text', tab, task: 'f1', seq: 2, text: '[galamay results]\\nc2 ok\\n[/galamay results]' });
    const sent = await engine.waitFor('delivery', () => true, WAIT_MS, before);
    if (!sent.ok) throw new Error(`not sent: ${JSON.stringify(sent)}`);
  });
} finally {
  b?.close();
  firefox?.kill();
  await engine.stop();
  await mock.close();
  await sleep(1500);
  try {
    cleanup();
  } catch {
    // Firefox may still hold a file; what is left lies in the test folder.
  }
}
// eslint-disable-next-line @typescript-eslint/no-unnecessary-condition -- set inside step()
process.exitCode = failed ? 1 : 0;
