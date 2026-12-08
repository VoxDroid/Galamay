// Drives the real release build of the app through tauri-driver and the Edge
// WebDriver (WebView2), and plays the browser extension with a real WebSocket
// client, as the engine's own tests do.

import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmdirSync, rmSync, writeFileSync } from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { remote } from 'webdriverio';
import WebSocket from 'ws';
import { appPath, edgeDriverPath, tauriDriverPath, webview2Version } from '../../scripts/e2e-setup.ts';

export const APP_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
export const SHOTS = path.join(APP_DIR, 'test', 'screenshots');
export const ORIGIN = 'chrome-extension://abcdefghijklmnopabcdefghijklmnop';
export const WAIT = 20_000;

export type Browser = WebdriverIO.Browser;

async function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.listen(0, '127.0.0.1', () => {
      const a = srv.address();
      srv.close(() => {
        if (a && typeof a === 'object') resolve(a.port);
        else reject(new Error('no port'));
      });
    });
  });
}

async function waitForPort(port: number, ms: number): Promise<void> {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    const ok = await new Promise<boolean>((resolve) => {
      const s = net.connect(port, '127.0.0.1', () => {
        s.end();
        resolve(true);
      });
      s.on('error', () => resolve(false));
    });
    if (ok) return;
    await sleep(100);
  }
  throw new Error(`tauri-driver did not listen on ${String(port)}`);
}

export const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

/**
 * Where the runs keep their folders. The paths show up in the screenshots,
 * so they must not contain the user's name: by default the shared Public
 * folder on Windows, which every user can write to. GALAMAY_E2E_ROOT
 * overrides it.
 */
export const RUN_ROOT =
  process.env['GALAMAY_E2E_ROOT'] ??
  (process.platform === 'win32'
    ? path.join(process.env['PUBLIC'] ?? 'C:\\Users\\Public', 'galamay-e2e')
    : path.join(os.tmpdir(), 'galamay-e2e'));

function checkRunRoot(): void {
  const name = os.userInfo().username.toLowerCase();
  if (name.length > 0 && RUN_ROOT.toLowerCase().includes(name)) {
    throw new Error(
      `The test folders would be under ${RUN_ROOT}, which contains the user name and would show in the screenshots. Set GALAMAY_E2E_ROOT to a folder without it.`,
    );
  }
}

/** A temporary data folder and folder to grant for one app run. */
export function tempDirs(): { data: string; root: string; cleanup: () => void } {
  checkRunRoot();
  mkdirSync(RUN_ROOT, { recursive: true });
  const base = mkdtempSync(path.join(RUN_ROOT, 'run-'));
  const data = path.join(base, 'data');
  const root = path.join(base, 'granted');
  mkdirSync(root, { recursive: true });
  return {
    data,
    root,
    cleanup: () => {
      rmSync(base, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
      try {
        // Only when no other run still uses it.
        rmdirSync(RUN_ROOT);
      } catch {
        // not empty, or already gone
      }
    },
  };
}

export interface App {
  browser: Browser;
  /** Ends the session (the app is closed by the driver) and the driver. */
  close: () => Promise<void>;
}

/** Starts the real app with its data in `dataDir`, through tauri-driver. */
export async function launch(dataDir: string, theme: 'light' | 'dark' = 'light'): Promise<App> {
  const port = await freePort();
  const nativePort = await freePort();
  const driver: ChildProcess = spawn(
    tauriDriverPath(),
    ['--port', String(port), '--native-port', String(nativePort), '--native-driver', edgeDriverPath(webview2Version())],
    { stdio: 'ignore', windowsHide: true },
  );
  try {
    await waitForPort(port, 15_000);
    const browser = await remote({
      hostname: '127.0.0.1',
      port,
      logLevel: 'error',
      connectionRetryCount: 0,
      capabilities: {
        // tauri-driver turns this into the Edge WebDriver's WebView2 options.
        'tauri:options': { application: appPath(), args: [`--data-dir=${dataDir}`] },
      } as WebdriverIO.Capabilities,
    });
    await browser.setTimeout({ implicit: 0 });
    await setTheme(browser, theme);
    return {
      browser,
      close: async () => {
        try {
          await browser.deleteSession();
        } catch {
          // the app may already be gone
        }
        driver.kill();
        await sleep(500);
      },
    };
  } catch (e) {
    driver.kill();
    throw e;
  }
}

/** Forces a theme for screenshots (the app follows the system otherwise). */
export async function setTheme(browser: Browser, theme: 'light' | 'dark' | 'system'): Promise<void> {
  await browser.execute((t: string) => {
    if (t === 'system') delete document.documentElement.dataset['theme'];
    else document.documentElement.dataset['theme'] = t;
  }, theme);
}

export async function byTestId(browser: Browser, id: string): Promise<WebdriverIO.Element> {
  const el = await browser.$(`[data-testid="${id}"]`);
  await el.waitForExist({ timeout: WAIT, timeoutMsg: `no [data-testid="${id}"]` });
  return el;
}

export async function clickTestId(browser: Browser, id: string): Promise<void> {
  const el = await byTestId(browser, id);
  await el.scrollIntoView({ block: 'center' });
  await el.waitForClickable({ timeout: WAIT, timeoutMsg: `[data-testid="${id}"] never became clickable` });
  await el.click();
}

export async function tab(browser: Browser, name: string): Promise<void> {
  await clickTestId(browser, `tab-${name}`);
}

export async function textOf(browser: Browser, id: string): Promise<string> {
  return (await byTestId(browser, id)).getText();
}

/** Waits until an element shows exactly `expected`, while the page may still be changing. */
export async function untilText(browser: Browser, id: string, expected: string, ms = WAIT): Promise<void> {
  let last = '';
  try {
    await until(
      `[data-testid="${id}"] to read "${expected}"`,
      async () => {
        try {
          const el = await browser.$(`[data-testid="${id}"]`);
          last = (await el.isExisting()) ? await el.getText() : '';
        } catch {
          // replaced while being read; read again
          last = '';
        }
        return last === expected;
      },
      ms,
    );
  } catch {
    throw new Error(`[data-testid="${id}"] reads "${last}", expected "${expected}"`);
  }
}

/** Waits until `f` holds. */
export async function until(what: string, f: () => Promise<boolean> | boolean, ms = WAIT): Promise<void> {
  const end = Date.now() + ms;
  for (;;) {
    if (await f()) return;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await sleep(100);
  }
}

/** Saves a screenshot of the window's page. */
export async function shot(browser: Browser, name: string): Promise<void> {
  mkdirSync(SHOTS, { recursive: true });
  // Let fonts and the reach animation settle.
  await browser.execute(() => document.fonts.ready.then(() => true));
  await sleep(350);
  const png = await browser.takeScreenshot();
  writeFileSync(path.join(SHOTS, `${name}.png`), Buffer.from(png, 'base64'));
}

/**
 * Closes the app's window the way the title bar's close button does: the
 * window gets WM_CLOSE. Finds the app by its data folder.
 */
export function closeWindowLikeUser(dataDir: string): void {
  execFileSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-NonInteractive',
      '-Command',
      "Get-CimInstance Win32_Process -Filter \"Name='galamay.exe'\" | Where-Object { $_.CommandLine -like ('*' + $env:GM_DIR + '*') } | ForEach-Object { [void](Get-Process -Id $_.ProcessId).CloseMainWindow() }",
    ],
    { env: { ...process.env, GM_DIR: dataDir }, stdio: 'ignore' },
  );
}

/** Whether something accepts connections on a local port. */
export function listening(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const s = net.connect(port, '127.0.0.1', () => {
      s.end();
      resolve(true);
    });
    s.on('error', () => resolve(false));
  });
}

/** Saves the same view in the light and the dark theme. */
export async function shots(browser: Browser, name: string): Promise<void> {
  await setTheme(browser, 'light');
  await shot(browser, `${name}-light`);
  await setTheme(browser, 'dark');
  await shot(browser, `${name}-dark`);
  await setTheme(browser, 'light');
}

/** The approval group whose request text contains `goal`. */
export async function groupFor(browser: Browser, goal: string): Promise<WebdriverIO.Element> {
  const end = Date.now() + WAIT;
  for (;;) {
    for (const g of await browser.$$('[data-testid="approval-group"]')) {
      if ((await g.getText()).includes(goal)) return g;
    }
    if (Date.now() > end) throw new Error(`timed out waiting for an approval group for "${goal}"`);
    await sleep(100);
  }
}

/** The history row whose request text contains `goal`. */
export async function rowFor(browser: Browser, goal: string): Promise<WebdriverIO.Element> {
  const end = Date.now() + WAIT;
  for (;;) {
    for (const r of await browser.$$('[data-testid="history-row"]')) {
      if ((await r.getText()).includes(goal)) return r;
    }
    if (Date.now() > end) throw new Error(`timed out waiting for a history row for "${goal}"`);
    await sleep(100);
  }
}

/** Brings a card's list of changes on screen and waits until its buttons unlock. */
export async function armed(group: WebdriverIO.Element, callId: string, which: 'allow' | 'deny'): Promise<WebdriverIO.Element> {
  const card = group.$(`[data-call="${callId}"]`);
  await card.waitForExist({ timeout: WAIT });
  await card.$('[data-testid="effects"]').scrollIntoView({ block: 'center' });
  const button = card.$(`[data-testid="${which}"]`);
  await button.waitForEnabled({ timeout: WAIT, timeoutMsg: `${which} on ${callId} never unlocked` });
  return button;
}

/** Answers one call the way a person would: a click, or a hold where needed. */
export async function answer(browser: Browser, group: WebdriverIO.Element, callId: string, which: 'allow' | 'deny'): Promise<void> {
  const button = await armed(group, callId, which);
  if ((await button.getText()).startsWith('Hold to')) await hold(browser, button);
  else await button.click();
}

/** Holds the pointer down on an element for `ms`, then releases. */
export async function hold(browser: Browser, el: WebdriverIO.Element, ms = 900): Promise<void> {
  await el.scrollIntoView({ block: 'center' });
  await browser
    .action('pointer', { parameters: { pointerType: 'mouse' } })
    .move({ origin: el })
    .down({ button: 0 })
    .pause(ms)
    .up({ button: 0 })
    .perform();
}

/** The port the app's engine listens on, read from the Status screen. */
export async function enginePort(browser: Browser): Promise<number> {
  await tab(browser, 'status');
  const t = await textOf(browser, 'port');
  const n = Number(t.trim());
  if (!Number.isInteger(n) || n <= 0) throw new Error(`no port on screen: ${t}`);
  return n;
}

type Json = Record<string, unknown>;

/** The browser extension's side of the link. */
export class Extension {
  private ws: WebSocket;
  private n = 0;
  private inbox: Json[] = [];
  private waiters: { pred: (m: Json) => boolean; resolve: (m: Json) => void }[] = [];
  closed = false;

  private constructor(ws: WebSocket) {
    this.ws = ws;
    ws.on('message', (data: WebSocket.RawData) => {
      const text = Array.isArray(data)
        ? Buffer.concat(data).toString('utf8')
        : Buffer.isBuffer(data)
          ? data.toString('utf8')
          : Buffer.from(data).toString('utf8');
      const m = JSON.parse(text) as Json;
      const i = this.waiters.findIndex((w) => w.pred(m));
      if (i >= 0) {
        const [w] = this.waiters.splice(i, 1);
        w?.resolve(m);
      } else {
        this.inbox.push(m);
      }
    });
    ws.on('close', () => {
      this.closed = true;
    });
  }

  static async connect(port: number): Promise<Extension> {
    const ws = new WebSocket(`ws://127.0.0.1:${String(port)}/link`, { headers: { Origin: ORIGIN } });
    await new Promise<void>((resolve, reject) => {
      ws.once('open', () => resolve());
      ws.once('error', reject);
    });
    return new Extension(ws);
  }

  send(m: Json): string {
    this.n += 1;
    const id = typeof m['id'] === 'string' ? m['id'] : `e${String(this.n)}`;
    this.ws.send(JSON.stringify({ v: 1, id, ...m }));
    return id;
  }

  expect(what: string, pred: (m: Json) => boolean, ms = WAIT): Promise<Json> {
    const i = this.inbox.findIndex(pred);
    if (i >= 0) {
      const [m] = this.inbox.splice(i, 1);
      if (m) return Promise.resolve(m);
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        reject(new Error(`no ${what} came; got ${JSON.stringify(this.inbox).slice(0, 2000)}`));
      }, ms);
      this.waiters.push({
        pred,
        resolve: (m) => {
          clearTimeout(timer);
          resolve(m);
        },
      });
    });
  }

  async pair(code: string): Promise<string> {
    this.send({ type: 'pair', code });
    const m = await this.expect('paired', (x) => x['type'] === 'paired');
    return String(m['token']);
  }

  async hello(token: string): Promise<void> {
    this.send({ type: 'hello', token, ext_version: '0.1.0-test' });
    await this.expect('welcome', (x) => x['type'] === 'welcome');
  }

  async chatReady(tab: number): Promise<void> {
    this.send({ type: 'chat_ready', tab, provider: 'chatgpt', chat: `chat${String(tab)}`, state: 'ready' });
    await this.expect('instructions', (x) => x['type'] === 'instructions' && x['tab'] === tab);
  }

  user(tab: number, text: string): void {
    this.send({ type: 'user_message', tab, text });
  }

  calls(tab: number, turn: number, calls: unknown[]): void {
    const text = `Here is the next step.\n\n\`\`\`galamay\n${JSON.stringify({ calls })}\n\`\`\``;
    this.send({ type: 'assistant_done', tab, chat: `chat${String(tab)}`, turn, text, complete: true });
  }

  /** Answers the next send_text for a tab as delivered; returns its text. */
  async deliverNext(tab: number): Promise<string> {
    const st = await this.expect('send_text', (x) => x['type'] === 'send_text' && x['tab'] === tab);
    this.send({ type: 'delivery', re: st['id'], ok: true });
    return String(st['text']);
  }

  async close(): Promise<void> {
    this.ws.close();
    await sleep(200);
  }
}

/** Forward slashes, as the AI writes paths. */
export const fwd = (p: string): string => p.replace(/\\/g, '/');
