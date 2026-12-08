/**
 * A hands-on driver: the real extension (apps/extension/dist/development) in
 * a visible Chromium, with the mock chat as the "AI", for a person who runs
 * the real desktop app by hand. No automated suite pairs those two real
 * programs; this script lets a person (or another program) do it step by step.
 *
 *   node tests/e2e/scripts/hands-on.ts
 *
 * It starts the mock chat on 127.0.0.1:47690 and Chromium with a fresh
 * profile, opens the mock chat and the side panel for that tab in two
 * windows, and makes a Downloads folder of small real files. It starts no
 * engine and never touches the engine's ports (47615 to 47624): start the
 * desktop app yourself with --data-dir set to the data folder it prints.
 *
 * Then it reads commands, one JSON object per line, from cmd.jsonl in its
 * folder, and appends one JSON result line per command to out.jsonl:
 *
 *   {"cmd":"pair","code":"123456"}           pair as a user would, from the side panel
 *   {"cmd":"say","text":"..."}                send a user message in the mock chat
 *   {"cmd":"reply","calls":[...],"prose":"..."}  queue the AI's next reply, with a call block
 *   {"cmd":"reply_text","text":"..."}         queue the AI's next reply, as written
 *   {"cmd":"panel"}                           the side panel's visible text
 *   {"cmd":"chat"}                            the chat transcript
 *   {"cmd":"click","target":"allow"}          allow, deny, undo or stop in the side panel
 *   {"cmd":"shot","name":"x"}                 screenshots of the pages into shots/
 *   {"cmd":"quit"}                            close everything, remove the profile
 *
 * Any command may carry an "id"; its result line repeats it.
 */
import { createRequire } from 'node:module';
import { existsSync, readdirSync, statSync } from 'node:fs';
import { appendFile, mkdir, mkdtemp, open, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import type { BrowserContext, Locator, Page, Worker } from '@playwright/test';
import { REPO_ROOT } from '../lib/paths.ts';
import { makeDownloads } from '../lib/files.ts';

const ROOT = path.join(process.env['PUBLIC'] ?? os.tmpdir(), 'galamay-hands-on');
const DATA_DIR = path.join(ROOT, 'data');
const DOWNLOADS = path.join(ROOT, 'Downloads');
const SHOTS = path.join(ROOT, 'shots');
const CMD_FILE = path.join(ROOT, 'cmd.jsonl');
const OUT_FILE = path.join(ROOT, 'out.jsonl');
const EXT_DIR = path.join(REPO_ROOT, 'apps', 'extension', 'dist', 'development');
const MOCK_URL = 'http://127.0.0.1:47690/';
/** How long a hold button is held at least, as a person holds it. */
const HOLD_MS = 700;

type Json = Record<string, unknown>;
interface MockWindow {
  mockChat: {
    enqueue(r: { text: string }): void;
    sent(): string[];
    messages(): Array<{ role: string; text: string; status: string }>;
  };
}

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

/** Polls `fn` until it returns a value that is not null, or throws `what` after `ms`. */
async function until<T>(what: string, ms: number, fn: () => Promise<T | null>): Promise<T> {
  const end = Date.now() + ms;
  let last = '';
  for (;;) {
    const v = await fn().catch((e: unknown) => {
      last = e instanceof Error ? e.message.split('\n')[0]! : String(e);
      return null;
    });
    if (v !== null) return v;
    if (Date.now() > end) throw new Error(last ? `${what} (${last})` : what);
    await sleep(200);
  }
}

/** Whether a file of the extension's sources is newer than its development build. */
function buildLooksOld(): boolean {
  const built = path.join(EXT_DIR, 'background.js');
  if (!existsSync(built)) return true;
  const at = statSync(built).mtimeMs;
  const walk = (dir: string): boolean =>
    readdirSync(dir, { withFileTypes: true }).some((e) => (e.isDirectory() ? walk(path.join(dir, e.name)) : statSync(path.join(dir, e.name)).mtimeMs > at));
  return walk(path.join(REPO_ROOT, 'apps', 'extension', 'src'));
}

// ---- start ------------------------------------------------------------------

if (!existsSync(path.join(EXT_DIR, 'manifest.json'))) {
  console.error(`${EXT_DIR} has no build. Run "pnpm build:dev" in apps/extension first.`);
  process.exit(1);
}
if (buildLooksOld()) console.log(`note: apps/extension/src has files newer than ${EXT_DIR}; run "pnpm build:dev" in apps/extension for the current extension.`);

const require = createRequire(path.join(REPO_ROOT, 'apps', 'extension', 'package.json'));
const { chromium } = require('@playwright/test') as typeof import('@playwright/test');

await mkdir(ROOT, { recursive: true });
await mkdir(SHOTS, { recursive: true });
await rm(DOWNLOADS, { recursive: true, force: true });
const made = await makeDownloads(DOWNLOADS, 30);
await writeFile(CMD_FILE, '');
await writeFile(OUT_FILE, '');

const mockModule = pathToFileURL(path.join(REPO_ROOT, 'apps', 'extension', 'test', 'mock-chat', 'server.ts')).href;
const { startMockChat } = (await import(mockModule)) as { startMockChat: () => Promise<{ url: string; close: () => Promise<void> }> };
let mock: { close: () => Promise<void> };
try {
  mock = await startMockChat();
} catch (e) {
  console.error(`The mock chat could not start on 127.0.0.1:47690 (is a test run using it?): ${String(e)}`);
  process.exit(1);
}

const profile = await mkdtemp(path.join(ROOT, 'profile-'));
const context: BrowserContext = await chromium.launchPersistentContext(profile, {
  channel: 'chromium',
  headless: false,
  viewport: null,
  args: [`--disable-extensions-except=${EXT_DIR}`, `--load-extension=${EXT_DIR}`, '--window-position=0,0', '--window-size=1000,960'],
});
let worker: Worker = context.serviceWorkers()[0] ?? (await context.waitForEvent('serviceworker'));
const extensionId = new URL(worker.url()).host;
const extUrl = (p: string): string => `chrome-extension://${extensionId}/${p}/index.html`;

/** The extension's service worker, found again if Chromium stopped it. */
async function sw(): Promise<Worker> {
  if (!context.serviceWorkers().includes(worker)) {
    worker = context.serviceWorkers()[0] ?? (await context.waitForEvent('serviceworker', { timeout: 15_000 }));
  }
  return worker;
}

/** Opens the mock chat, finds its tab, and opens the side panel for it in a window of its own. */
async function openPages(): Promise<{ chat: Page; panel: Page }> {
  const chat = context.pages()[0] ?? (await context.newPage());
  await chat.goto(MOCK_URL);
  await chat.waitForFunction(() => Boolean((window as unknown as Partial<MockWindow>).mockChat));
  // The extension has no `tabs` permission, so the tab is the one its own
  // state lists once the mock chat page has reported itself.
  const tab = await until('the extension did not see the mock chat tab', 20_000, async () =>
    (await sw()).evaluate(async () => {
      const c = (globalThis as unknown as { chrome: { storage: { session: { get(k: string): Promise<Record<string, { tabs?: Record<string, unknown> } | undefined>> } } } }).chrome;
      const tabs = Object.keys((await c.storage.session.get('galamay.state'))['galamay.state']?.tabs ?? {});
      return tabs.length === 1 ? Number(tabs[0]) : null;
    }),
  );
  const panelUrl = `${extUrl('sidepanel')}?tab=${tab}`;
  const opened = context.waitForEvent('page', { predicate: (p) => p.url().startsWith(extUrl('sidepanel')), timeout: 15_000 });
  await (await sw()).evaluate(async (u) => {
    const c = (globalThis as unknown as { chrome: { windows: { create(o: object): Promise<unknown> } } }).chrome;
    await c.windows.create({ url: u, left: 1010, top: 0, width: 560, height: 960, focused: false });
  }, panelUrl);
  const panel = await opened;
  await panel.getByTestId('sidepanel').waitFor({ timeout: 15_000 });
  return { chat, panel };
}

let chat: Page;
let panel: Page;
try {
  ({ chat, panel } = await openPages());
} catch (e) {
  console.error(`Could not set up the pages: ${e instanceof Error ? e.message : String(e)}`);
  await quit();
  process.exit(1);
}
let pairPage: Page | null = null;

console.log(`Downloads folder (${made.files.length} files): ${DOWNLOADS}`);
console.log(`Start the desktop app with: --data-dir=${DATA_DIR}`);
console.log(`Commands: append JSON lines to ${CMD_FILE}`);
console.log(`Results:  ${OUT_FILE}`);
console.log(`Screenshots: ${SHOTS}`);

// ---- what a person does ---------------------------------------------------------

/** Clicks like a person: a hold button is held at least 700 ms and until it has done its work. */
async function press(button: Locator, hold: boolean): Promise<boolean> {
  await until('the button stayed disabled', 20_000, async () => ((await button.isEnabled()) ? true : null));
  const held = hold || (await button.getAttribute('data-hold')) === 'true';
  if (!held) {
    await button.click();
    return false;
  }
  await button.scrollIntoViewIfNeeded();
  const b = await button.boundingBox();
  if (!b) throw new Error('the button is not on screen');
  const page = button.page();
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await page.mouse.down();
  try {
    await sleep(HOLD_MS);
    const end = Date.now() + 15_000;
    while (Date.now() < end && (await button.isVisible().catch(() => false)) && (await button.isEnabled().catch(() => false))) await sleep(100);
  } finally {
    await page.mouse.up();
  }
  return true;
}

async function linkStatus(): Promise<{ kind: string | null; text: string }> {
  const el = panel.getByTestId('link-status');
  return { kind: await el.getAttribute('data-kind'), text: (await el.innerText()).replace(/\s+/g, ' ').trim() };
}

/** The status line once it has kept the same kind and text for two seconds (at most a minute). */
async function settledStatus(): Promise<{ kind: string | null; text: string }> {
  let last = await linkStatus();
  let since = Date.now();
  const end = Date.now() + 60_000;
  while (Date.now() - since < 2_000 && Date.now() < end) {
    await sleep(250);
    const now = await linkStatus();
    if (now.kind !== last.kind || now.text !== last.text) {
      last = now;
      since = Date.now();
    }
  }
  return last;
}

async function pair(code: string): Promise<Json> {
  // From the side panel, as a person would: its "Pair with the app" button
  // opens the pairing page. When it is not offered (already paired), the
  // pairing page is opened at its own address.
  const button = panel.getByTestId('open-pairing');
  if (pairPage && !pairPage.isClosed()) {
    await pairPage.reload();
  } else if (await button.isVisible()) {
    const opened = context.waitForEvent('page', { predicate: (p) => p.url().startsWith(extUrl('pair')), timeout: 15_000 });
    await button.click();
    pairPage = await opened;
  } else {
    pairPage = await context.newPage();
    await pairPage.goto(extUrl('pair'));
  }
  await pairPage.bringToFront();
  const input = pairPage.getByTestId('pair-code');
  await input.click();
  await pairPage.keyboard.press('Control+A');
  await pairPage.keyboard.press('Backspace');
  await pairPage.keyboard.type(code, { delay: 90 });
  await pairPage.getByTestId('pair-submit').click();
  const result = pairPage.getByTestId('pair-result');
  await result.waitFor({ timeout: 150_000 });
  const out: Json = {
    ok: (await result.getAttribute('data-ok')) === 'true',
    result: (await result.innerText()).replace(/\s+/g, ' ').trim(),
  };
  for (const a of ['reason', 'cause', 'kept']) {
    const v = await result.getAttribute(`data-${a}`);
    if (v !== null) out[a] = v;
  }
  const s = await settledStatus();
  return { ...out, status: s.text, status_kind: s.kind };
}

async function say(text: string): Promise<Json> {
  const before = await chat.evaluate(() => (window as unknown as MockWindow).mockChat.sent().length);
  await chat.bringToFront();
  await chat.locator('#composer').click();
  await chat.keyboard.insertText(text);
  await chat.keyboard.press('Enter');
  const sent = await until('nothing was sent within 15 seconds', 15_000, async () => {
    const all = await chat.evaluate(() => (window as unknown as MockWindow).mockChat.sent());
    return all.length > before ? all[all.length - 1]! : null;
  }).catch(() => null);
  return sent === null ? { ok: false, error: 'nothing was sent within 15 seconds (is the AI still answering?)' } : { ok: true, sent };
}

async function enqueue(text: string): Promise<Json> {
  await chat.evaluate((t) => (window as unknown as MockWindow).mockChat.enqueue({ text: t }), text);
  return { ok: true, queued: text };
}

/** The call block the AI writes (docs/protocol.md section 4), after a line of prose. */
function replyText(calls: unknown[], prose: string): string {
  return `${prose}\n\n${['```galamay', JSON.stringify({ calls }), '```'].join('\n')}`;
}

async function click(target: string, hold: boolean): Promise<Json> {
  const box = panel.getByTestId('approval');
  const pick: Record<string, () => Locator> = {
    allow: () => box.getByTestId('allow-all').or(box.getByTestId('allow-call')).first(),
    deny: () => box.getByTestId('deny-all').or(box.getByTestId('deny-call')).first(),
    undo: () => panel.getByTestId('undo').last(),
    stop: () => panel.getByTestId('stop').last(),
  };
  const which = pick[target];
  if (!which) return { ok: false, error: `target must be allow, deny, undo or stop, not ${JSON.stringify(target)}` };
  const button = which();
  const there = await until('', 5_000, async () => ((await button.count()) > 0 ? true : null)).catch(() => false);
  if (!there) return { ok: false, error: `the side panel shows no ${target} button` };
  const testid = await button.getAttribute('data-testid', { timeout: 2_000 }).catch(() => target);
  await panel.bringToFront();
  const held = await press(button, hold);
  await sleep(500);
  return { ok: true, clicked: testid, held };
}

async function shot(name: string): Promise<Json> {
  const safe = name.replace(/[^A-Za-z0-9_-]+/g, '_').slice(0, 60) || 'shot';
  const files: string[] = [];
  const pages: Array<[string, Page | null]> = [['chat', chat], ['panel', panel], ['pair', pairPage]];
  for (const [kind, p] of pages) {
    if (!p || p.isClosed()) continue;
    const file = path.join(SHOTS, `${safe}-${kind}.png`);
    await p.screenshot({ path: file, fullPage: true });
    files.push(file);
  }
  return { ok: true, files };
}

async function quit(): Promise<void> {
  await context.close().catch(() => undefined);
  await mock.close().catch(() => undefined);
  for (let i = 0; i < 10; i++) {
    try {
      await rm(profile, { recursive: true, force: true });
      break;
    } catch {
      // Chromium can hold a file for a moment after it closed.
      await sleep(500);
    }
  }
}

async function run(c: Json): Promise<Json> {
  switch (c['cmd']) {
    case 'pair':
      if (!/^\d{6}$/.test(String(c['code'] ?? ''))) return { ok: false, error: 'code must be six digits' };
      return pair(String(c['code']));
    case 'say':
      return say(String(c['text'] ?? ''));
    case 'reply':
      if (!Array.isArray(c['calls'])) return { ok: false, error: 'calls must be a list' };
      return enqueue(replyText(c['calls'], typeof c['prose'] === 'string' ? c['prose'] : 'Working on it.'));
    case 'reply_text':
      return enqueue(String(c['text'] ?? ''));
    case 'panel':
      return { ok: true, text: await panel.locator('body').innerText() };
    case 'chat': {
      const messages = await chat.evaluate(() => (window as unknown as MockWindow).mockChat.messages());
      return { ok: true, text: messages.map((m) => `${m.role} (${m.status}):\n${m.text}`).join('\n\n'), messages };
    }
    case 'click':
      return click(String(c['target'] ?? ''), c['hold'] === true);
    case 'shot':
      return shot(String(c['name'] ?? 'shot'));
    case 'quit':
      return { ok: true };
    default:
      return { ok: false, error: `unknown command ${JSON.stringify(c['cmd'])}` };
  }
}

// ---- the command loop -----------------------------------------------------------

let stopping = false;
const finish = async (code: number): Promise<never> => {
  stopping = true;
  await quit();
  process.exit(code);
};
process.on('SIGINT', () => void finish(130));
context.on('close', () => {
  if (!stopping) {
    console.log('The browser was closed; stopping.');
    void finish(0);
  }
});

console.log('READY');
let offset = 0;
let partial = '';
for (;;) {
  const size = statSync(CMD_FILE).size;
  if (size < offset) offset = 0;
  if (size > offset) {
    const fh = await open(CMD_FILE, 'r');
    const buf = Buffer.alloc(size - offset);
    await fh.read(buf, 0, buf.length, offset);
    await fh.close();
    offset = size;
    partial += buf.toString('utf8');
    const lines = partial.split('\n');
    partial = lines.pop() ?? '';
    for (const line of lines) {
      if (line.trim() === '') continue;
      let c: Json;
      let result: Json;
      try {
        c = JSON.parse(line) as Json;
      } catch (e) {
        await appendFile(OUT_FILE, `${JSON.stringify({ ok: false, error: `not JSON: ${String(e)}`, line })}\n`);
        continue;
      }
      const started = Date.now();
      try {
        result = await run(c);
      } catch (e) {
        result = { ok: false, error: e instanceof Error ? e.message.split('\n')[0] : String(e) };
      }
      const out = { ...(c['id'] !== undefined ? { id: c['id'] } : {}), cmd: c['cmd'], ...result, ms: Date.now() - started };
      await appendFile(OUT_FILE, `${JSON.stringify(out)}\n`);
      console.log(`${String(c['cmd'])}: ${out.ok ? 'ok' : `failed: ${String(out.error)}`}`);
      if (c['cmd'] === 'quit') await finish(0);
    }
  }
  await sleep(200);
}
