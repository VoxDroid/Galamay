/**
 * The whole system for one test: the real engine, Chromium with the
 * development extension, the mock chat, and a temporary folder of real
 * files. Each test gets its own engine data folder, browser profile and
 * files; everything is removed afterwards and no process is left behind.
 */
import { test as base, chromium, expect, type BrowserContext, type Page, type Worker } from '@playwright/test';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { Galamayd, busyPortsBelow, type Json } from './galamayd.ts';
import { EXTENSION_DIR } from './paths.ts';
import { fwd, removeTree, tempDir } from './files.ts';
import { browserPids } from './procs.ts';
import { upgrade } from './net.ts';

export const MOCK_ORIGIN = 'http://127.0.0.1:47690';
export const MOCK_URL = `${MOCK_ORIGIN}/`;

export interface MockReply {
  text: string;
  chunks?: number | string[];
  delayMs?: number;
  startDelayMs?: number;
  stallAfterChunks?: number;
  cutoffAfterChunks?: number;
}

type MockWindow = {
  mockChat: {
    enqueue(r: MockReply): void;
    sent(): string[];
    messages(): Array<{ role: string; text: string; status: string }>;
    holdSendButton(ms: number): void;
    composerModel(): string;
    resume(): void;
    setBanner(kind: string | null): void;
  };
};

export interface Chat {
  page: Page;
  tab: number;
}

/** The fenced call block the AI writes (docs/protocol.md section 4). */
export function block(calls: unknown[]): string {
  return ['```galamay', JSON.stringify({ calls }), '```'].join('\n');
}

/** A reply with a little prose in front of the call block, like a real model. */
export function reply(calls: unknown[], prose = 'Working on it.'): string {
  return `${prose}\n\n${block(calls)}`;
}



export class Harness {
  engine!: Galamayd;
  context: BrowserContext | null = null;
  extensionId = '';
  readonly profileDir: string;
  readonly dataDir: string;
  /** A folder for the test's own files (the granted folders go in here). */
  readonly filesDir: string;
  private contexts: BrowserContext[] = [];

  readonly sandbox: string;

  constructor(sandbox: string) {
    this.sandbox = sandbox;
    this.profileDir = path.join(sandbox, 'profile');
    this.dataDir = path.join(sandbox, 'galamay-data');
    this.filesDir = path.join(sandbox, 'files');
  }

  async startEngine(port?: number): Promise<Galamayd> {
    await mkdir(this.dataDir, { recursive: true });
    await mkdir(this.filesDir, { recursive: true });
    for (let i = 0; ; i++) {
      this.engine = new Galamayd(this.dataDir, port);
      try {
        await this.engine.start();
        return this.engine;
      } catch (e) {
        // Another program took the free port it picked before galamayd could
        // bind it: pick again. A port the test asked for is the test's to handle.
        if (port !== undefined || i === 4 || !/could not be used/.test(String(e))) throw e;
        this.retired.push(this.engine);
        test.info().annotations.push({ type: 'environment', description: `a port was taken by another program while galamayd started: ${String(e)}` });
      }
    }
  }

  /** Starts `galamayd` again on the same data folder and port, after a stop or kill. */
  async restartEngine(): Promise<Json> {
    const old = this.engine;
    const next = new Galamayd(this.dataDir, old.port);
    let first: Json = null;
    for (let i = 0; i < 20; i++) {
      try {
        first = await next.start();
        break;
      } catch (e) {
        // The old process's port can take a moment to free up.
        if (i === 19) throw e;
        await new Promise((r) => setTimeout(r, 500));
      }
    }
    this.engine = next;
    this.retired.push(old);
    // Lines printed at start (recovered, warning) come before the first reply.
    await next.cmd('status');
    return first;
  }

  readonly retired: Galamayd[] = [];

  /** Starts Chromium with the extension, on this test's profile or on `profileDir`. */
  async launchBrowser(profileDir = this.profileDir): Promise<BrowserContext> {
    const context = await chromium.launchPersistentContext(profileDir, {
      channel: 'chromium',
      headless: true,
      args: [`--disable-extensions-except=${EXTENSION_DIR}`, `--load-extension=${EXTENSION_DIR}`],
    });
    this.context = context;
    this.contexts.push(context);
    let [sw] = context.serviceWorkers();
    sw ??= await context.waitForEvent('serviceworker');
    this.extensionId = new URL(sw.url()).host;
    return context;
  }

  async closeBrowser(): Promise<void> {
    const c = this.context;
    this.context = null;
    if (c) await c.close().catch(() => undefined);
  }

  /**
   * Kills every Chromium process of this test's profile at once, like a
   * crash or a power cut: no tab gets to say it is closing.
   */
  async killBrowserHard(): Promise<void> {
    const pids = browserPids(this.profileDir);
    if (pids.length === 0) throw new Error('no browser process found for this profile');
    for (const pid of pids) {
      try {
        process.kill(pid, 'SIGKILL');
      } catch {
        // already gone
      }
    }
    const c = this.context;
    this.context = null;
    await c?.close().catch(() => undefined);
    await expect.poll(() => browserPids(this.profileDir).length, { timeout: 15_000 }).toBe(0);
  }

  get ctx(): BrowserContext {
    if (!this.context) throw new Error('the browser is not running');
    return this.context;
  }

  async serviceWorker(): Promise<Worker> {
    let [sw] = this.ctx.serviceWorkers();
    sw ??= await this.ctx.waitForEvent('serviceworker', { timeout: 15_000 });
    return sw;
  }

  /** Stops the extension's service worker the way the browser does when it is idle. */
  async stopServiceWorker(): Promise<void> {
    const page = await this.ctx.newPage();
    await page.goto(this.pageUrl('pair'));
    const cdp = await this.ctx.newCDPSession(page);
    await cdp.send('ServiceWorker.enable');
    await cdp.send('ServiceWorker.stopAllWorkers');
    await cdp.detach();
    await page.close();
  }

  pageUrl(page: 'sidepanel' | 'pair', tab?: number): string {
    const b = `chrome-extension://${this.extensionId}/${page}/index.html`;
    return tab === undefined ? b : `${b}?tab=${tab}`;
  }

  /**
   * Pairs through the extension's pairing page with a code from the real
   * engine, then sets how Galamay works in the side panel as a user would. A
   * fresh install works only in the chats the user chooses ("Only when I
   * ask"); most flows set "Every chat" so each chat page is used at once, and
   * the flows that pass `'ask'` choose their chat with `useChat`.
   */
  async pair(mode: 'every' | 'ask' | 'off' = 'every'): Promise<void> {
    const code = await this.engine.pairingCode();
    const page = await this.ctx.newPage();
    await page.goto(this.pageUrl('pair'));
    // The sixth digit sends the code.
    await page.getByTestId('pair-code').fill(code);
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-ok', 'true', { timeout: 20_000 });
    await this.waitConnected();
    await page.goto(this.pageUrl('sidepanel'));
    await page.getByTestId('open-settings').click();
    const radio = page.getByTestId(`mode-${mode}`);
    await radio.check();
    await expect(page.getByTestId('switches')).toHaveAttribute('data-mode', mode);
    await page.close();
  }

  /** "Use Galamay in this chat" in the side panel of the tab, as a user chooses a chat under "Only when I ask". */
  async useChat(panel: Page): Promise<void> {
    await panel.getByTestId('use-chat').click();
    // Once it is chosen there is nothing left to offer.
    await expect(panel.getByTestId('use-chat')).toHaveCount(0);
  }

  async waitConnected(timeoutMs = 30_000): Promise<void> {
    await expect
      .poll(async () => (this.engine.running ? (await this.engine.cmd('status')).connected : false), { timeout: timeoutMs })
      .toBe(true);
  }

  /** The extension's own record of its state (chrome.storage.session). */
  async extState(): Promise<Json> {
    const sw = await this.serviceWorker();
    return sw.evaluate(async () => {
      const c = (globalThis as unknown as { chrome: { storage: { session: { get(k: string): Promise<Record<string, unknown>> } } } }).chrome;
      const got = await c.storage.session.get('galamay.state');
      return got['galamay.state'] ?? null;
    });
  }

  /** What the extension keeps in chrome.storage.local (its pairing, and anything else). */
  async extLocal(): Promise<Record<string, Json>> {
    const sw = await this.serviceWorker();
    return sw.evaluate(async () => {
      const c = (globalThis as unknown as { chrome: { storage: { local: { get(k: null): Promise<Record<string, unknown>> } } } }).chrome;
      return (await c.storage.local.get(null)) as Record<string, Json>;
    });
  }

  /** Writes into the extension's chrome.storage.local, as an older version would have left it. */
  async setExtLocal(items: Record<string, unknown>, remove: string[] = []): Promise<void> {
    const sw = await this.serviceWorker();
    await sw.evaluate(
      async ({ items, remove }) => {
        const c = (globalThis as unknown as { chrome: { storage: { local: { set(i: object): Promise<void>; remove(k: string[]): Promise<void> } } } }).chrome;
        if (remove.length) await c.storage.local.remove(remove);
        await c.storage.local.set(items);
      },
      { items, remove },
    );
  }

  /** The link key the extension stored when it paired (64 hex digits), or null. */
  async extLinkKey(): Promise<string | null> {
    const p = (await this.extLocal())['galamay.pairing'];
    return p && p.version === 3 && typeof p.link_key === 'string' ? p.link_key : null;
  }

  /**
   * Starts keeping the lines the extension's service worker logs (its own
   * `[galamay]` lines), from now until the worker stops. `extLog` reads them.
   */
  async captureExtLog(): Promise<void> {
    const sw = await this.serviceWorker();
    await sw.evaluate(() => {
      const g = globalThis as unknown as { __e2eLog?: string[]; console: Console };
      if (g.__e2eLog) {
        g.__e2eLog.length = 0;
        return;
      }
      g.__e2eLog = [];
      const info = g.console.info.bind(g.console);
      g.console.info = (...a: unknown[]) => {
        g.__e2eLog!.push(a.map(String).join(' '));
        info(...a);
      };
    });
  }

  /** The lines kept since `captureExtLog`, or null when the worker was restarted since. */
  async extLog(): Promise<string[] | null> {
    const sw = await this.serviceWorker();
    return sw.evaluate(() => (globalThis as unknown as { __e2eLog?: string[] }).__e2eLog ?? null);
  }

  /** The engine's pairing record (pairing.json in its data folder), or null. */
  async enginePairing(): Promise<Json> {
    try {
      return JSON.parse(await readFile(path.join(this.dataDir, 'pairing.json'), 'utf8'));
    } catch {
      return null;
    }
  }

  /** The link status the side panel shows: its kind and, when looking, what it found. */
  async linkStatus(page: Page): Promise<{ kind: string | null; found: string | null; text: string }> {
    const el = page.getByTestId('link-status');
    return {
      kind: await el.getAttribute('data-kind'),
      found: await el.getAttribute('data-found'),
      text: (await el.innerText()).replace(/\s+/g, ' ').trim(),
    };
  }

  async tabIdOf(marker: string): Promise<number> {
    const sw = await this.serviceWorker();
    const id = await sw.evaluate(async (m) => {
      const c = (globalThis as unknown as { chrome: { tabs: { query(q: object): Promise<Array<{ id?: number; url?: string }>> } } }).chrome;
      const tabs = await c.tabs.query({});
      return tabs.find((t) => (t.url ?? '').includes(m))?.id ?? null;
    }, marker);
    if (id === null) throw new Error(`no tab with ${marker}`);
    return id;
  }

  /**
   * Opens the mock chat in a new tab and waits until the extension has the
   * tab as a ready chat with the engine's instruction block.
   */
  async openChat(url = MOCK_URL): Promise<Chat> {
    const known = new Set(Object.keys((await this.extState())?.tabs ?? {}));
    const page = await this.ctx.newPage();
    await page.goto(url);
    let tab = -1;
    await expect
      .poll(
        async () => {
          const s = await this.extState().catch(() => null);
          const fresh = Object.keys(s?.tabs ?? {}).filter((k) => !known.has(k));
          if (fresh.length === 1) tab = Number(fresh[0]);
          return fresh.length;
        },
        { timeout: 20_000 },
      )
      .toBe(1);
    await this.waitTabReady(tab);
    return { page, tab };
  }

  async waitTabReady(tab: number, timeoutMs = 20_000): Promise<void> {
    await expect
      .poll(
        async () => {
          const s = await this.extState().catch(() => null);
          const t = s?.tabs?.[String(tab)];
          return Boolean(t && t.live && t.state === 'ready' && typeof t.instructions === 'string');
        },
        { timeout: timeoutMs },
      )
      .toBe(true);
  }

  async panel(tab: number): Promise<Page> {
    const page = await this.ctx.newPage();
    await page.goto(this.pageUrl('sidepanel', tab));
    await expect(page.getByTestId('sidepanel')).toBeVisible();
    return page;
  }

  async grant(dir: string, access: 'read' | 'read_write' = 'read_write'): Promise<string> {
    const r = await this.engine.addScope(fwd(dir), access);
    return r.path as string;
  }

  /** Makes a folder for the test's files inside the sandbox. */
  async folder(name: string): Promise<string> {
    const p = path.join(this.filesDir, name);
    await mkdir(p, { recursive: true });
    return p;
  }

  private cleanups: Array<() => unknown> = [];

  /** Runs `fn` when the test ends, before the browser and engines are stopped. */
  onDispose(fn: () => unknown): void {
    this.cleanups.push(fn);
  }

  async dispose(): Promise<string[]> {
    const problems: string[] = [];
    for (const fn of this.cleanups.reverse()) {
      try {
        await fn();
      } catch {
        // keep cleaning up
      }
    }
    for (const c of this.contexts) await c.close().catch(() => undefined);
    for (const e of [...this.retired, this.engine]) {
      if (!e) continue;
      if (e.running) await e.stop().catch(() => undefined);
    }
    return problems;
  }
}

// ---- the mock chat as the AI and the user --------------------------------

export const mock = {
  async enqueue(page: Page, ...replies: Array<MockReply | string>): Promise<void> {
    for (const r of replies) {
      const rr = typeof r === 'string' ? { text: r } : r;
      await page.evaluate((x) => (window as unknown as MockWindow).mockChat.enqueue(x), rr);
    }
  },
  sent(page: Page): Promise<string[]> {
    return page.evaluate(() => (window as unknown as MockWindow).mockChat.sent());
  },
  messages(page: Page): Promise<Array<{ role: string; text: string; status: string }>> {
    return page.evaluate(() => (window as unknown as MockWindow).mockChat.messages());
  },
  holdSend(page: Page, ms: number): Promise<void> {
    return page.evaluate((m) => (window as unknown as MockWindow).mockChat.holdSendButton(m), ms);
  },
  /** Lets a reply scripted with `stallAfterChunks` go on streaming. */
  resume(page: Page): Promise<void> {
    return page.evaluate(() => (window as unknown as MockWindow).mockChat.resume());
  },
  /**
   * Queues `n` replies that are written only when the AI starts each one,
   * by `body`: the source of a function `(sent, step, ctx)` that gets every
   * message sent so far in the chat (results included), the reply's number
   * from 0, and `ctx`, and returns the reply text. So the "AI" can read the
   * results it was given, like a real one. Steps listed in `ctx.stallAt`
   * stream one chunk and wait for `mock.resume`.
   */
  async enqueueFn(page: Page, n: number, body: string, ctx: Record<string, unknown> = {}): Promise<void> {
    await page.evaluate(
      ({ n, body, ctx }) => {
        const w = window as unknown as MockWindow;
        const fn = new Function('sent', 'step', 'ctx', body) as (sent: string[], step: number, ctx: unknown) => string;
        const stallAt = (ctx['stallAt'] as number[] | undefined) ?? [];
        const counter = ((window as unknown as { __scripted?: { step: number } }).__scripted ??= { step: 0 });
        for (let i = 0; i < n; i++) {
          let text: string | null = null;
          let mine = -1;
          const entry = {
            // Saved to sessionStorage without running the script.
            toJSON: () => ({ text: '(scripted reply)' }),
            get text(): string {
              if (text === null) {
                mine = counter.step++;
                text = String(fn(w.mockChat.sent(), mine, ctx));
              }
              return text;
            },
            get stallAfterChunks(): number | undefined {
              return stallAt.includes(mine) ? 1 : undefined;
            },
          };
          w.mockChat.enqueue(entry as unknown as MockReply);
        }
      },
      { n, body, ctx },
    );
  },
  composer(page: Page): Promise<string> {
    return page.evaluate(() => (window as unknown as MockWindow).mockChat.composerModel());
  },
  async results(page: Page): Promise<string[]> {
    return (await this.sent(page)).filter((t) => t.startsWith('[galamay results]'));
  },
  /** Waits until at least `n` results messages were sent in this page, returns the n-th. */
  async waitResults(page: Page, n: number, timeoutMs = 30_000): Promise<string> {
    await expect.poll(async () => (await this.results(page)).length, { timeout: timeoutMs }).toBeGreaterThanOrEqual(n);
    return (await this.results(page))[n - 1]!;
  },
};

/** Types into the mock chat as the user, with real key events. */
export async function userSends(page: Page, text: string): Promise<void> {
  await page.locator('#composer').click();
  await page.keyboard.insertText(text);
  await page.keyboard.press('Enter');
}

/** Results blocks of one results message, by call id. */
export function parseResults(text: string): Map<string, { tool: string; status: string; body: string }> {
  const out = new Map<string, { tool: string; status: string; body: string }>();
  const re = /^\[result id=(\S+) tool=(\S+) status=(\S+)\]\n([\s\S]*?)\n\[\/result\]$/gm;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text))) out.set(m[1]!, { tool: m[2]!, status: m[3]!, body: m[4]! });
  return out;
}

/**
 * The suite never lets the extension talk to an engine it did not start. A
 * program on a lower port of the range that accepts this extension's origin
 * (another Galamay engine, usually) would be asked first, so the test waits
 * up to a minute for it to go away and is skipped if it stays.
 */
export async function avoidForeignEngines(h: Harness): Promise<void> {
  const origin = `chrome-extension://${h.extensionId}`;
  const deadline = Date.now() + 60_000;
  for (;;) {
    const busy = await busyPortsBelow(h.engine.port);
    const open: number[] = [];
    for (const p of busy) if ((await upgrade(p, { Origin: origin }).catch(() => 0)) === 101) open.push(p);
    if (open.length === 0) {
      if (busy.length > 0) test.info().annotations.push({ type: 'environment', description: `ports ${busy.join(', ')} were in use; galamayd ran on ${h.engine.port}` });
      return;
    }
    if (Date.now() > deadline) {
      test.skip(true, `another program on port ${open.join(', ')} accepts this extension and would be asked before galamayd on ${h.engine.port}`);
      return;
    }
    await new Promise((r) => setTimeout(r, 2000));
  }
}

// ---- fixtures -------------------------------------------------------------

interface Fixtures {
  h: Harness;
  /** A harness with the engine running and the browser paired. */
  g: Harness;
}

export const test = base.extend<Fixtures>({
  // eslint-disable-next-line no-empty-pattern
  h: async ({}, use, testInfo) => {
    const sandbox = await tempDir('t');
    const h = new Harness(sandbox);
    try {
      await use(h);
    } finally {
      await h.dispose();
      if (testInfo.status !== testInfo.expectedStatus || process.env['GALAMAY_E2E_KEEP_LOGS']) {
        const lines = [...h.retired, h.engine]
          .filter(Boolean)
          .flatMap((e, i) => [`--- galamayd process ${i + 1} ---`, ...e.lines.map((l) => JSON.stringify(l.value)), ...e.stderr]);
        const file = testInfo.outputPath('galamayd.log');
        await mkdir(path.dirname(file), { recursive: true });
        await writeFile(file, lines.join('\n'));
        await testInfo.attach('galamayd.log', { path: file, contentType: 'text/plain' });
      }
      await removeTree(sandbox);
    }
  },
  g: async ({ h }, use) => {
    await h.startEngine();
    await h.launchBrowser();
    await avoidForeignEngines(h);
    await h.pair();
    await use(h);
  },
});

export { expect };
