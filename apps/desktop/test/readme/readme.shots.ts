// Takes the screenshots of the README (docs/images/app-*.png) from the real
// release build with a real engine, a granted folder and a client that plays
// the browser extension, as the window tests do. Nothing in them is drawn.
//
// It works in a folder of its own, which must not exist yet and which it
// leaves there: delete it by hand afterwards. `GALAMAY_README_FOLDER` names
// another one.

import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { afterAll, beforeAll, expect, it } from 'vitest';
import {
  APP_DIR,
  Extension,
  answer,
  byTestId,
  clickTestId,
  enginePort,
  fwd,
  groupFor,
  launch,
  rowFor,
  setTheme,
  sleep,
  tab,
  textOf,
  until,
  untilText,
  viewport,
  type App,
  type Browser,
} from '../e2e/harness.ts';

const OUT = path.resolve(APP_DIR, '../../docs/images');
// The folder's path is in the pictures, so it has no name of a user in it.
const BASE = process.env['GALAMAY_README_FOLDER'] ?? path.join(process.env['PUBLIC'] ?? 'C:\\Users\\Public', 'Demo');
const TRIP = path.join(BASE, 'Trip');
const at = (rel: string): string => `${fwd(TRIP)}/${rel}`;

const CHATGPT = { provider: 'chatgpt', name: 'ChatGPT', title: 'Summer trip' };
const GEMINI = { provider: 'gemini', name: 'Gemini', title: 'Trip papers' };
const PHOTOS = ['IMG_0412.jpg', 'IMG_0413.jpg', 'IMG_0414.jpg'];

let app: App | undefined;
let b: Browser;
let ext: Extension | undefined;

/** The page at twice the pixels, for sharp pictures on any screen. */
const sharp = (width: number, height: number): Promise<void> => viewport(b, { width, height, scale: 2 });

async function take(name: string): Promise<void> {
  for (const theme of ['light', 'dark'] as const) {
    await setTheme(b, theme);
    // Long enough for the arm to come to rest.
    await sleep(2500);
    writeFileSync(path.join(OUT, `app-${name}-${theme}.png`), Buffer.from(await b.takeScreenshot(), 'base64'));
  }
  await setTheme(b, 'light');
}

beforeAll(async () => {
  if (existsSync(BASE)) throw new Error(`${BASE} exists: delete it, or name another one in GALAMAY_README_FOLDER.`);
  mkdirSync(path.join(TRIP, 'Bookings'), { recursive: true });
  for (const f of PHOTOS) writeFileSync(path.join(TRIP, f), 'photo');
  writeFileSync(path.join(TRIP, 'tickets.pdf'), 'pdf');
  writeFileSync(path.join(TRIP, 'plan.md'), '# Plan\n\nFriday: arrive at 14:00\nSaturday: museum\nSunday: ferry at 09:30\n');
  mkdirSync(OUT, { recursive: true });
  app = await launch(path.join(BASE, 'data'));
  b = app.browser;
  await sharp(1120, 780);
});

afterAll(async () => {
  await ext?.close().catch(() => undefined);
  await app?.close();
});

it('takes the pictures', async () => {
  const port = await enginePort(b);
  await tab(b, 'pairing');
  await clickTestId(b, 'start-pairing');
  const code = (await textOf(b, 'pairing-code')).replace(/\D/g, '');
  const pairing = await Extension.connect(port);
  const key = await pairing.pairExchange(code);
  await pairing.hello(key);
  await pairing.close();
  const link = await Extension.connect(port);
  ext = link;
  await link.hello(key, { browser: 'chrome', platform: 'windows' });
  await byTestId(b, 'paired');

  await tab(b, 'folders');
  await (await byTestId(b, 'typed-path')).setValue(fwd(TRIP));
  await clickTestId(b, 'typed-next');
  await byTestId(b, 'grant-panel');
  await b.$('input[value="read_write"]').click();
  await clickTestId(b, 'grant');
  await byTestId(b, 'folder-row');

  const done = (n: number, turn: number): void => {
    link.send({ type: 'assistant_done', tab: n, chat: `chat${String(n)}`, turn, text: 'Done.', complete: true });
  };

  // A task that is done, with four changes to undo.
  await link.chatReady(1, CHATGPT);
  link.user(1, 'Put the photos into a folder of their own');
  link.calls(1, 1, [
    { id: 'c1', tool: 'fs.mkdir', args: { path: at('Photos') } },
    ...PHOTOS.map((f, i) => ({ id: `c${String(i + 2)}`, tool: 'fs.move', args: { from: at(f), to: at(`Photos/${f}`) } })),
  ]);
  await tab(b, 'approvals');
  const photos = await groupFor(b, 'Put the photos');
  for (const c of ['c1', 'c2', 'c3', 'c4']) await answer(b, photos, c, 'allow');
  expect(await link.deliverNext(1)).toContain('status=ok');
  done(1, 2);

  link.user(1, 'Write a packing list');
  link.calls(1, 3, [{ id: 'c1', tool: 'fs.write', args: { path: at('packing.md'), content: '# Packing\n\n- passport\n- charger\n- rain coat\n' } }]);
  await answer(b, await groupFor(b, 'Write a packing list'), 'c1', 'allow');
  await link.deliverNext(1);
  done(1, 4);

  await tab(b, 'history');
  const row = await rowFor(b, 'Put the photos');
  await until('the task to be done', async () => (await row.getAttribute('data-state')) === 'done');
  await row.$('.row-btn').click();
  await until('its steps', async () => (await b.$$('[data-testid="step"]')).length === 4);
  await take('history');

  // One question, which the arm holds up.
  await link.chatReady(2, GEMINI);
  link.user(2, 'File the tickets with the bookings');
  link.calls(2, 1, [{ id: 'c1', tool: 'fs.move', args: { from: at('tickets.pdf'), to: at('Bookings/tickets.pdf') } }]);
  await tab(b, 'status');
  await untilText(b, 'status-headline', 'One question for you');
  await take('home');
  await tab(b, 'approvals');
  await answer(b, await groupFor(b, 'File the tickets'), 'c1', 'allow');
  await link.deliverNext(2);
  done(2, 2);

  // A change inside a file, line by line.
  link.user(2, 'The ferry leaves later now, fix the plan');
  link.calls(2, 3, [{ id: 'c1', tool: 'fs.edit', args: { path: at('plan.md'), edits: [{ old: 'Sunday: ferry at 09:30', new: 'Sunday: ferry at 11:15' }] } }]);
  const plan = await groupFor(b, 'The ferry leaves later');
  await plan.$('[data-call="c1"]').waitForExist();
  await sleep(1200);
  await b.execute(() => document.querySelector('main')?.scrollTo({ top: 0 }));
  // Taller, so the answers are in the picture.
  await sharp(1120, 1040);
  await take('approvals');
  await sharp(1120, 780);
  await answer(b, plan, 'c1', 'deny');
  await link.deliverNext(2);

  await tab(b, 'look');
  await take('look');
});
