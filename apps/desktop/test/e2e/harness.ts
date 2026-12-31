// Drives the real release build of the app through tauri-driver and the Edge
// WebDriver (WebView2), and plays the browser extension with a real WebSocket
// client, as the engine's own tests do.

import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { randomBytes, timingSafeEqual } from 'node:crypto';
import { mkdirSync, mkdtempSync, rmdirSync, rmSync, writeFileSync } from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { remote } from 'webdriverio';
import WebSocket from 'ws';
import { appPath, edgeDriverPath, tauriDriverPath, webview2Version } from '../../scripts/e2e-setup.ts';
import { ExtensionParty, b64, sessionProof, unb64 } from './cpace.ts';

export const APP_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
export const SHOTS = path.join(APP_DIR, 'test', 'screenshots');
export const ORIGIN = 'chrome-extension://abcdefghijklmnopabcdefghijklmnop';
export const WAIT = 20_000;

export type Browser = WebdriverIO.Browser;

/**
 * The Edge WebDriver starts the WebView2 browser process with
 * `--enable-logging` (any value but `handle`), and that process then opens a
 * console window, titled with the path of msedgewebview2.exe, on the user's
 * screen. `--enable-logging=handle` replaces it and opens none. (The driver
 * sets the environment variable WebView2 reads for such arguments itself, so
 * it has to go through the session's `webviewOptions`.)
 */
const WEBVIEW_ARGS = ['--enable-logging=handle'];

/**
 * The environment every copy of the app is started with. The app puts its
 * window far outside every monitor, without the focus, out of the taskbar and
 * with no tray icon, so a run never shows on the user's screen (it honours
 * this only together with the data folder the tests give it). The window is
 * not hidden or minimized: a page that is may stop drawing, and the
 * screenshots would be blank. `GALAMAY_E2E_VISIBLE=1` puts the window where a
 * person can watch it, to look at a failing test.
 */
export function appEnv(): NodeJS.ProcessEnv {
  const env = { ...process.env };
  if (process.env['GALAMAY_E2E_VISIBLE'] === '1') delete env['GALAMAY_TEST_OFFSCREEN'];
  else env['GALAMAY_TEST_OFFSCREEN'] = '1';
  return env;
}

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

/**
 * A new installation does not ask; most cases are about the question. A data
 * folder with no record of the mode gets one that says Manual.
 */
function asksFirst(data: string): void {
  try {
    mkdirSync(data, { recursive: true });
    writeFileSync(path.join(data, 'engine-mode.json'), '{"version":1,"mode":"manual"}', { flag: 'wx' });
  } catch {
    // there is a record already, or a file stands where the folder would be
  }
}

/**
 * Runs a PowerShell script with `GALAMAY_E2E_DIR` set to `dir`. For names
 * Node cannot write or remove: it turns an unpaired surrogate into U+FFFD.
 */
function powershell(dir: string, script: string): void {
  execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], {
    env: { ...process.env, GALAMAY_E2E_DIR: dir },
    stdio: 'pipe',
  });
}

/**
 * Creates a file in `dir` named `before`, an unpaired surrogate (U+D800)
 * and `after`, as a name that is not valid Unicode can be on Windows. The
 * script itself holds only ASCII.
 */
export function writeFileWithUnpairedSurrogate(dir: string, before: string, after: string): void {
  if (!/^[\w.-]*$/.test(before + after)) throw new Error('plain names only');
  powershell(dir, `[System.IO.File]::WriteAllText((Join-Path $env:GALAMAY_E2E_DIR ('${before}' + [char]0xD800 + '${after}')), 'x')`);
}

/** Whether `dir` holds a file whose name has an unpaired surrogate. */
export function hasNameWithUnpairedSurrogate(dir: string): boolean {
  const out = execFileSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', '@([System.IO.Directory]::GetFiles($env:GALAMAY_E2E_DIR) | Where-Object { $_.Contains([char]0xD800) }).Count'],
    { env: { ...process.env, GALAMAY_E2E_DIR: dir }, encoding: 'utf8' },
  );
  return out.trim() !== '0';
}

/** Removes a folder and everything in it, whatever the names. */
export function removeTree(dir: string): void {
  powershell(dir, '[System.IO.Directory]::Delete($env:GALAMAY_E2E_DIR, $true)');
}

export interface App {
  browser: Browser;
  /** Ends the session (the app is closed by the driver) and the driver. */
  close: () => Promise<void>;
}

/** Starts the real app with its data in `dataDir`, through tauri-driver. */
export async function launch(dataDir: string, theme: 'light' | 'dark' = 'light', extra: string[] = []): Promise<App> {
  asksFirst(dataDir);
  const port = await freePort();
  const nativePort = await freePort();
  const driver: ChildProcess = spawn(
    tauriDriverPath(),
    ['--port', String(port), '--native-port', String(nativePort), '--native-driver', edgeDriverPath(webview2Version())],
    { stdio: 'ignore', windowsHide: true, env: appEnv() },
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
        'tauri:options': {
          application: appPath(),
          args: [`--data-dir=${dataDir}`, ...extra],
          webviewOptions: { additionalBrowserArguments: WEBVIEW_ARGS },
        },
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

/** The places of the menu; every other page is a row of Settings. */
const MENU = new Set(['status', 'approvals', 'history', 'folders', 'settings']);

export async function tab(browser: Browser, name: string): Promise<void> {
  if (!MENU.has(name)) await clickTestId(browser, 'tab-settings');
  await clickTestId(browser, `tab-${name}`);
  // The page comes in over a third of a second, and an element that is still invisible reads as ''.
  await until('the page to be in', () =>
    browser.execute(() => !(document.querySelector('main')?.getAnimations({ subtree: true }) ?? []).some((a) => a instanceof CSSAnimation && a.animationName.endsWith('page-in') && a.playState === 'running')),
  );
}

/** The text an element shows this moment, '' while it is not visible. */
export async function textNow(browser: Browser, id: string): Promise<string> {
  return (await byTestId(browser, id)).getText();
}

/**
 * The text of an element. Things that appear after a click (the questions, the
 * notices) fade in over 200 ms (the reach animation, opacity 0 at its first
 * frame), and WebDriver reads '' for an element that is not visible. So an
 * empty read is repeated, for at most a second, until the text is there.
 */
export async function textOf(browser: Browser, id: string): Promise<string> {
  let text = await textNow(browser, id);
  if (text !== '') return text;
  try {
    await until(`[data-testid="${id}"] to show its text`, async () => (text = await textNow(browser, id)) !== '', 1000);
  } catch {
    // Really empty: the caller's own check says so.
  }
  return text;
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

/** Gives the page another size, with `scale` pixels for each of its own; without a size it fits the window again. */
export async function viewport(browser: Browser, size: { width: number; height: number; scale?: number } | null): Promise<void> {
  const r = await fetch(`http://127.0.0.1:${String(browser.options.port)}/session/${browser.sessionId}/ms/cdp/execute`, {
    method: 'POST',
    body: JSON.stringify(
      size
        ? { cmd: 'Emulation.setDeviceMetricsOverride', params: { width: size.width, height: size.height, deviceScaleFactor: size.scale ?? 1, mobile: false } }
        : { cmd: 'Emulation.clearDeviceMetricsOverride', params: {} },
    ),
  });
  if (!r.ok) throw new Error(`the page did not take its size: ${await r.text()}`);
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
/** Whether a copy of the app with this data folder is still running. */
export function appRunning(dataDir: string): boolean {
  const out = execFileSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-NonInteractive',
      '-Command',
      "@(Get-CimInstance Win32_Process -Filter \"Name='galamay.exe'\" | Where-Object { $_.CommandLine -like ('*' + $env:GM_DIR + '*') }).Count",
    ],
    { env: { ...process.env, GM_DIR: dataDir }, encoding: 'utf8' },
  );
  return Number(out.trim()) > 0;
}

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

/**
 * Whether the app with this data folder shows its main window. Asks Windows
 * about the window itself: the process also owns other top-level windows
 * that count as visible (the single-instance and event-loop windows), so the
 * process's main window handle says nothing once the main window is hidden.
 */
export function windowShown(dataDir: string): boolean {
  const out = execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', MAIN_WINDOW_SHOWN], {
    env: { ...process.env, GM_DIR: dataDir },
    encoding: 'utf8',
  });
  return Number(out.trim()) > 0;
}

const MAIN_WINDOW_SHOWN = String.raw`
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class GalamayWindows {
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  public static int Shown(uint want) {
    int n = 0;
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      var c = new StringBuilder(64); GetClassName(h, c, 64);
      if (pid == want && c.ToString() == "Tauri Window" && IsWindowVisible(h)) n++;
      return true;
    }, IntPtr.Zero);
    return n;
  }
}
"@
$n = 0
Get-CimInstance Win32_Process -Filter "Name='galamay.exe'" | Where-Object { $_.CommandLine -like ('*' + $env:GM_DIR + '*') } | ForEach-Object { $n += [GalamayWindows]::Shown([uint32]$_.ProcessId) }
$n
`;

/**
 * Brings the hidden window back the way starting Galamay again does: the
 * second copy hands over to the running one, which shows its window.
 */
export async function showAgain(dataDir: string): Promise<void> {
  execFileSync(appPath(), [`--data-dir=${dataDir}`], { stdio: 'ignore', windowsHide: true, timeout: WAIT, env: appEnv() });
  await until('the window to show again', () => windowShown(dataDir));
}

function pwsh(script: string, env: Record<string, string> = {}): string {
  return execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], {
    env: { ...process.env, ...env },
    encoding: 'utf8',
  });
}

/**
 * Stands in for the system clipboard: the window's clipboard writes are
 * recorded and never reach Windows, so a test never touches the clipboard of
 * the person whose machine it runs on.
 */
export async function recordCopies(browser: Browser): Promise<void> {
  await browser.execute(() => {
    const w = window as unknown as { __copied?: string[] };
    if (w.__copied) return;
    w.__copied = [];
    navigator.clipboard.writeText = (text: string) => {
      w.__copied?.push(text);
      return Promise.resolve();
    };
  });
}

/** What the window copied since `recordCopies`. */
export async function copied(browser: Browser): Promise<string[]> {
  return browser.execute(() => (window as unknown as { __copied?: string[] }).__copied ?? []);
}

const RUN_KEY = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run';
const APPROVED_KEY = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run';

/** The Run value Galamay writes for this data folder, or null. */
export function runValue(dataDir: string): string | null {
  const out = pwsh(
    `$v = (Get-ItemProperty -Path '${RUN_KEY}' -Name $env:GM_NAME -ErrorAction SilentlyContinue).$env:GM_NAME; if ($null -eq $v) { 'none' } else { 'value:' + $v }`,
    { GM_NAME: `Galamay (${dataDir})` },
  ).trim();
  return out.startsWith('value:') ? out.slice(6) : null;
}

/** Removes what a test left in the Run keys for this data folder. */
export function removeRunValue(dataDir: string): void {
  pwsh(
    `foreach ($k in '${RUN_KEY}', '${APPROVED_KEY}') { Remove-ItemProperty -Path $k -Name $env:GM_NAME -ErrorAction SilentlyContinue }; exit 0`,
    { GM_NAME: `Galamay (${dataDir})` },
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
  // The end of what will change, or of the command, unlocks the buttons once
  // seen; a box that scrolls inside the card has an end of its own.
  for (const end of await card.$$('.end')) await end.scrollIntoView({ block: 'center' });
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

/** Opens the connection's details on Home, which are folded away. */
export async function openDetails(browser: Browser): Promise<void> {
  if ((await (await byTestId(browser, 'connection-details')).getAttribute('open')) === null) {
    await browser.$('[data-testid="connection-details"] > summary').click();
  }
}

/** The port the app's engine listens on, read from the connection's details on Home. */
export async function enginePort(browser: Browser): Promise<number> {
  await tab(browser, 'status');
  await openDetails(browser);
  const t = await textOf(browser, 'port');
  const n = Number(t.trim());
  if (!Number.isInteger(n) || n <= 0) throw new Error(`no port on screen: ${t}`);
  return n;
}

type Json = Record<string, unknown>;

function raw(v: unknown, len: number): Uint8Array {
  const b = unb64(v);
  if (b.length !== len) throw new Error(`not ${String(len)} bytes`);
  return b;
}

/**
 * Holds back the window's reloads of the approval list, as a slow or busy
 * window would, so the request on screen can fall behind the one waiting in
 * the engine. Everything else, the user's answer included, goes through.
 * The window's calls to the app travel as requests to the IPC host, so the
 * page's fetch is wrapped; the app itself is not changed.
 */
export async function holdApprovalRefresh(browser: Browser): Promise<void> {
  await browser.execute(() => {
    const w = window as unknown as {
      __gmHold?: { orig: typeof fetch; held: (() => void)[]; decided: number };
    };
    const orig = window.fetch.bind(window);
    const hold = { orig, held: [] as (() => void)[], decided: 0 };
    w.__gmHold = hold;
    const command = (input: RequestInfo | URL): string => {
      try {
        const u = new URL(input instanceof Request ? input.url : String(input));
        return u.hostname.startsWith('ipc.') || u.protocol === 'ipc:' ? u.pathname.replace(/^\//, '') : '';
      } catch {
        return '';
      }
    };
    window.fetch = (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
      const cmd = command(input);
      const probe = new Headers(init?.headers).has('X-Galamay-Test-Probe');
      if (cmd === 'decide') {
        const p = orig(input, init);
        const done = (): void => {
          hold.decided += 1;
        };
        p.then(done, done);
        return p;
      }
      if ((cmd === 'approvals' || cmd === 'snapshot') && !probe) {
        return new Promise((resolve, reject) => {
          hold.held.push(() => {
            orig(input, init).then(resolve, reject);
          });
        });
      }
      return orig(input, init);
    };
  });
}

/** The approvals waiting in the engine now, read past the hold as JSON. */
export async function engineApprovals(browser: Browser): Promise<string> {
  return browser.execute(async () => {
    type Invoke = (cmd: string, args?: unknown, opts?: unknown) => Promise<unknown>;
    const w = window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } };
    const list = await w.__TAURI_INTERNALS__.invoke('approvals', {}, { headers: { 'X-Galamay-Test-Probe': '1' } });
    return JSON.stringify(list);
  });
}

/** How many answers the window sent while the refresh was held. */
export async function heldDecisions(browser: Browser): Promise<number> {
  return browser.execute(() => (window as unknown as { __gmHold?: { decided: number } }).__gmHold?.decided ?? 0);
}

/** Lets the held reloads run, against the engine as it is now. */
export async function releaseApprovalRefresh(browser: Browser): Promise<void> {
  await browser.execute(() => {
    const w = window as unknown as { __gmHold?: { orig: typeof fetch; held: (() => void)[] } };
    const hold = w.__gmHold;
    if (!hold) return;
    window.fetch = hold.orig;
    delete w.__gmHold;
    for (const run of hold.held.splice(0)) run();
  });
}

/** What the page saw of a request's lock: when, and whether it could be allowed. */
export interface LockSeen {
  at: number;
  armed: string | null;
  allow: boolean;
}

/** Lets the page note each change of the lock on the request whose card holds `text`, from the moment the card appears. */
export async function watchLock(browser: Browser, text: string): Promise<void> {
  await browser.execute((words: string) => {
    const seen: LockSeen[] = [];
    (window as unknown as { __gmLock?: LockSeen[] }).__gmLock = seen;
    new MutationObserver(() => {
      const card = [...document.querySelectorAll('[data-testid="approval-call"]')].find((c) => c.textContent.includes(words));
      if (!card) return;
      const allow = card.querySelector<HTMLButtonElement>('[data-testid="allow"]');
      const now = { at: performance.now(), armed: card.getAttribute('data-armed'), allow: allow !== null && !allow.disabled };
      const last = seen.at(-1);
      if (last?.armed !== now.armed || last.allow !== now.allow) seen.push(now);
    }).observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  }, text);
}

export async function lockSeen(browser: Browser): Promise<LockSeen[]> {
  return browser.execute(() => (window as unknown as { __gmLock?: LockSeen[] }).__gmLock ?? []);
}

/** The browser extension's side of the link, link version 3. */
export class Extension {
  private ws: WebSocket;
  private readonly port: number;
  private n = 0;
  private inbox: Json[] = [];
  private waiters: { pred: (m: Json) => boolean; resolve: (m: Json) => void }[] = [];
  closed = false;

  private constructor(ws: WebSocket, port: number) {
    this.ws = ws;
    this.port = port;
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
    return new Extension(ws, port);
  }

  send(m: Json): string {
    this.n += 1;
    const id = typeof m['id'] === 'string' ? m['id'] : `e${String(this.n)}`;
    this.ws.send(JSON.stringify({ v: 3, id, ...m }));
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

  private answerTo(id: string): Promise<Json> {
    return this.expect(`answer to ${id}`, (x) => x['re'] === id);
  }

  /**
   * Pairing as the extension runs it (protocol section 2): the exchange,
   * then the session exchange with the new key on the same connection,
   * which is what makes the engine store the pairing.
   */
  async pair(code: string): Promise<Uint8Array> {
    const key = await this.pairExchange(code);
    await this.hello(key);
    return key;
  }

  /**
   * The pairing exchange alone: `pair`, the extension's CPace share after
   * the `pair_challenge`, its tag after the engine's share, and the link key
   * kept only if the engine's tag is right. Until a session exchange on this
   * connection confirms it, the engine holds the key as pending.
   */
  async pairExchange(code: string): Promise<Uint8Array> {
    const ne = new Uint8Array(randomBytes(32));
    const ch = await this.answerTo(this.send({ type: 'pair', nonce: b64(ne) }));
    if (ch['type'] !== 'pair_challenge') throw new Error(`pairing refused: ${JSON.stringify(ch)}`);
    const party = new ExtensionParty(code, ORIGIN, this.port, ne, raw(ch['nonce'], 32));
    const reply = await this.answerTo(this.send({ type: 'pair_share', share: b64(party.share) }));
    if (reply['type'] !== 'pair_reply') throw new Error(`pairing refused: ${JSON.stringify(reply)}`);
    const keys = party.finish(raw(reply['share'], 32));
    const m = await this.answerTo(this.send({ type: 'pair_confirm', confirm: b64(keys.ta) }));
    if (m['type'] !== 'paired') throw new Error(`pairing refused: ${JSON.stringify(m)}`);
    if (!timingSafeEqual(raw(m['confirm'], 64), keys.tb)) throw new Error('the engine did not confirm the code');
    return keys.linkKey;
  }

  /**
   * Starts a pairing exchange with a code and leaves before it ends: the
   * share is sent, so the attempt counts, but no tag follows.
   */
  async pairUnfinished(code: string): Promise<void> {
    const ne = new Uint8Array(randomBytes(32));
    const ch = await this.answerTo(this.send({ type: 'pair', nonce: b64(ne) }));
    if (ch['type'] !== 'pair_challenge') throw new Error(`pairing refused: ${JSON.stringify(ch)}`);
    const party = new ExtensionParty(code, ORIGIN, this.port, ne, raw(ch['nonce'], 32));
    const reply = await this.answerTo(this.send({ type: 'pair_share', share: b64(party.share) }));
    if (reply['type'] !== 'pair_reply') throw new Error(`pairing refused: ${JSON.stringify(reply)}`);
    await this.close();
  }

  /**
   * Opens a session with the link key from pairing. `client` is the browser
   * the extension says it runs in: it comes in `client_info`, once the
   * session is proven (protocol section 3), not in `hello`.
   */
  async hello(key: Uint8Array, client?: { browser: string; browser_version?: string; platform?: string }): Promise<void> {
    const ne = new Uint8Array(randomBytes(32));
    const ch = await this.answerTo(this.send({ type: 'hello', nonce: b64(ne), ext_version: '0.1.0-test' }));
    if (ch['type'] !== 'challenge') throw new Error(`session refused: ${JSON.stringify(ch)}`);
    const ng = raw(ch['nonce'], 32);
    if (!timingSafeEqual(raw(ch['proof'], 32), sessionProof(key, 'galamay link engine v2', this.port, ne, ng))) {
      throw new Error('the engine did not prove the link key');
    }
    const w = await this.answerTo(this.send({ type: 'prove', proof: b64(sessionProof(key, 'galamay link extension v2', this.port, ne, ng)) }));
    if (w['type'] !== 'welcome') throw new Error(`session refused: ${JSON.stringify(w)}`);
    if (client) this.send({ type: 'client_info', ...client });
  }

  /** A reply too large to send: no text, only its length (protocol section 3). */
  oversize(tab: number, turn: number, chars: number): void {
    this.send({ type: 'assistant_done', tab, chat: `chat${String(tab)}`, turn, oversize: { chars, limit: 170_000 }, complete: true });
  }

  /** A chat page is ready; `on` names its site and gives the title the page shows. */
  async chatReady(tab: number, on?: { provider: string; name: string; title?: string }): Promise<void> {
    this.send({
      type: 'chat_ready',
      tab,
      provider: on?.provider ?? 'chatgpt',
      chat: `chat${String(tab)}`,
      state: 'ready',
      ...(on ? { provider_name: on.name } : {}),
      ...(on?.title === undefined ? {} : { title: on.title }),
    });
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

  /**
   * Answers the next `probe` for a tab as the extension does. With `ok` false
   * it is a page that does not look the way the site's adapter expects: no
   * message box found. Returns once the answer is sent.
   */
  async answerProbe(tab: number, ok: boolean, provider = 'grok'): Promise<void> {
    const p = await this.expect('probe', (x) => x['type'] === 'probe' && x['tab'] === tab);
    this.send({
      type: 'probe_result',
      re: p['id'],
      tab,
      provider,
      ok,
      checks: ok
        ? [
            { name: 'composer', found: 1 },
            { name: 'send_button', found: 1 },
            { name: 'chat_id', found: 1 },
          ]
        : [
            { name: 'composer', found: 0 },
            { name: 'send_button', found: 0 },
            { name: 'chat_id', found: 1 },
          ],
      busy: false,
      composer_chars: 0,
    });
  }

  async close(): Promise<void> {
    this.ws.close();
    await sleep(200);
  }
}

/** Forward slashes, as the AI writes paths. */
export const fwd = (p: string): string => p.replace(/\\/g, '/');
