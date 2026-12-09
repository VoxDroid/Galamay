/**
 * Serving a chat site's fixture pages at the site's real address, for the
 * browser tests of the sites added after the first five (the first five
 * have the same helpers in providers.spec.ts). Nothing reaches the real
 * sites: every request to their origins is answered here.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import type { BrowserContext, Page } from '@playwright/test';
import type { FakeEngine } from './fake-engine.ts';

const FIXTURES = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'fixtures', 'providers');
export const CALL = '{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/Users/me/Downloads"}}]}';
/** A made-up conversation id in the form these sites use. */
export const UUID = '11111111-2222-4333-8444-555555555555';

export function fixture(site: string, state: string): string {
  return readFileSync(path.join(FIXTURES, site, `2026-12-09-${state}.html`), 'utf8');
}

/** Answers every request to `origin` with the fixture page for its path, or an empty 404. */
export async function serve(context: BrowserContext, origin: string, pages: Record<string, string>): Promise<void> {
  await context.route(`${origin}/**`, async (route) => {
    const html = pages[new URL(route.request().url()).pathname];
    await route.fulfill(html === undefined ? { status: 404, body: '' } : { status: 200, contentType: 'text/html; charset=utf-8', body: html });
  });
}

/** Opens `url` in a new page and returns it with the tab id the engine was told. */
export async function open(context: BrowserContext, engine: FakeEngine, url: string): Promise<{ page: Page; tab: number }> {
  const known = new Set(engine.all('chat_ready').map((m) => m.tab));
  const page = await context.newPage();
  await page.goto(url);
  const ready = await engine.waitFor('chat_ready', (m) => !known.has(m.tab));
  return { page, tab: ready.tab };
}
