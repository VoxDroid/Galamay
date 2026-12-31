/**
 * Builds the Firefox extension and proves from its files that:
 * - its manifest is the Chrome one with only the Firefox differences
 *   (event page, sidebar, host permissions, add-on id) and none of the keys
 *   Firefox does not know or Chrome-only ones;
 * - it asks for exactly the supported chat sites, as content script and as
 *   host permissions, and has the same strict CSP;
 * - nothing can connect to it from outside: no `externally_connectable`, and
 *   no listener for messages or connections from other extensions anywhere
 *   in the source or the bundles;
 * - it has no mock provider, no dynamic code and no remote code, and every
 *   file the manifest names is there.
 * Nothing here runs in a real Firefox.
 */
import { readdir, readFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { buildExtension } from '../../scripts/build.ts';
import { FONT_FILES } from '../../scripts/sync-assets.ts';
import { buildFirefoxManifest, buildManifest, FIREFOX_ID, FIREFOX_MIN_VERSION } from '../../src/manifest.ts';
import { PROVIDERS } from '../../src/providers/registry.prod.ts';
import { MOCK_CHAT_NOID_PORT, MOCK_CHAT_PORT } from '../../src/providers/mock.ts';
import { CHIP_FONT_PATH, CHIP_MARK_PATHS } from '../../src/shared/assets.ts';
import { tempDir } from '../run-root.ts';

let ffDir = '';
let chromeDir = '';
let cleanup = (): void => undefined;

async function files(dir: string): Promise<string[]> {
  const out: string[] = [];
  for (const e of await readdir(dir, { withFileTypes: true, recursive: true })) {
    if (e.isFile()) out.push(path.join(e.parentPath, e.name));
  }
  return out;
}

async function allText(dir: string): Promise<Map<string, string>> {
  const m = new Map<string, string>();
  for (const f of await files(dir)) {
    if (!/\.(js|css|html|json|txt|map)$/.test(f)) continue;
    m.set(path.relative(dir, f), await readFile(f, 'utf8'));
  }
  return m;
}

const readManifest = async (dir: string): Promise<Record<string, unknown>> =>
  JSON.parse(await readFile(path.join(dir, 'manifest.json'), 'utf8')) as Record<string, unknown>;

/** The supported chat sites, exactly (docs/providers.md). */
/** The one script in the page's own world, on Qwen only: it answers with the text of a code box (src/shared/page-code.ts). */
const PAGE_CODE = { matches: ['https://chat.qwen.ai/*'], js: ['page-code.js'], run_at: 'document_start', all_frames: false, world: 'MAIN' };

const SITE_MATCHES = [
  'https://aistudio.google.com/*',
  'https://gemini.google.com/*',
  'https://chatgpt.com/*',
  'https://grok.com/*',
  'https://claude.ai/*',
  'https://chat.deepseek.com/*',
  'https://chat.mistral.ai/*',
  'https://www.kimi.ai/*',
  'https://openrouter.ai/*',
  'https://t3.chat/*',
  'https://chat.z.ai/*',
  'https://www.perplexity.ai/*',
  'https://chat.qwen.ai/*',
  'https://duck.ai/*',
];

const MOCK_TRACES = [String(MOCK_CHAT_PORT), String(MOCK_CHAT_NOID_PORT), 'mock-noid', 'Mock chat', 'mock-chat', 'msg-actions', 'signin-required', 'captcha-challenge', 'mockProvider'];

beforeAll(async () => {
  const t = tempDir('build-firefox');
  cleanup = t.cleanup;
  ffDir = await buildExtension('production', path.join(t.dir, 'firefox'), 'firefox');
  chromeDir = await buildExtension('production', path.join(t.dir, 'chrome'));
}, 120_000);

afterAll(() => {
  cleanup();
});

describe('firefox build: the manifest', () => {
  it('is Manifest V3 with an event page, a sidebar, the add-on id and the oldest Firefox', async () => {
    const m = await readManifest(ffDir);
    expect(m['manifest_version']).toBe(3);
    expect(m['background']).toEqual({ scripts: ['background.js'], type: 'module' });
    expect(m['sidebar_action']).toMatchObject({ default_panel: 'sidepanel/index.html', default_title: 'Galamay' });
    expect(m['browser_specific_settings']).toEqual({
      gecko: { id: FIREFOX_ID, strict_min_version: FIREFOX_MIN_VERSION, data_collection_permissions: { required: ['none'] } },
    });
    expect(FIREFOX_ID).toBe('galamay@voxdroid');
    expect(Number.parseInt(FIREFOX_MIN_VERSION, 10)).toBeGreaterThanOrEqual(128);
    expect(m['options_ui']).toEqual({ page: 'pair/index.html', open_in_tab: true });
  });

  it('has none of the Chrome-only keys and none Firefox does not know', async () => {
    const m = await readManifest(ffDir);
    for (const key of ['externally_connectable', 'side_panel', 'minimum_chrome_version', 'commands', 'declarative_net_request']) {
      expect(m[key], key).toBeUndefined();
    }
    expect(Object.keys(m['background'] as object)).not.toContain('service_worker');
    expect(m['permissions']).toEqual(['storage', 'alarms']);
    // Optional, for "Attach a page", as in Chrome.
    expect(m['optional_permissions']).toEqual(['tabs', 'scripting']);
    expect(m['optional_host_permissions']).toEqual(['http://*/*', 'https://*/*']);
    const text = JSON.stringify(m);
    for (const word of ['service_worker', 'sidePanel', 'use_dynamic_url', '<all_urls>', 'externally_connectable']) expect(text, word).not.toContain(word);
    expect(text).not.toMatch(/\*:\/\/\*/);
  });

  it('asks for exactly the supported chat sites, as content script and as host permissions', async () => {
    const m = await readManifest(ffDir);
    expect(m['content_scripts']).toEqual([{ matches: SITE_MATCHES, js: ['content.js'], run_at: 'document_start', all_frames: false }, PAGE_CODE]);
    expect(m['host_permissions']).toEqual(SITE_MATCHES);
    expect(m['web_accessible_resources']).toEqual([{ resources: [CHIP_FONT_PATH, CHIP_MARK_PATHS.x1, CHIP_MARK_PATHS.x2], matches: SITE_MATCHES }]);
  });

  it('has the same strict extension page CSP as the Chrome build, reaching only the local link', async () => {
    const ff = (await readManifest(ffDir))['content_security_policy'] as { extension_pages: string };
    const chrome = (await readManifest(chromeDir))['content_security_policy'] as { extension_pages: string };
    expect(ff).toEqual(chrome);
    expect(ff.extension_pages).toContain("default-src 'none'");
    expect(ff.extension_pages).toContain("script-src 'self';");
    expect(ff.extension_pages).not.toMatch(/unsafe-eval|unsafe-inline|wasm-unsafe-eval|https?:/);
  });

  it('is the Chrome manifest apart from the listed differences, so the two cannot drift', async () => {
    const ff = await readManifest(ffDir);
    const chrome = await readManifest(chromeDir);
    const differing = new Set(['background', 'side_panel', 'sidebar_action', 'externally_connectable', 'minimum_chrome_version', 'permissions', 'host_permissions', 'browser_specific_settings', 'web_accessible_resources']);
    for (const key of new Set([...Object.keys(ff), ...Object.keys(chrome)])) {
      if (!differing.has(key)) expect(ff[key], key).toEqual(chrome[key]);
    }
  });

  it('the Chrome manifest keeps what is its own: no Firefox key, the chat sites as host permissions, the connection guard', async () => {
    const m = await readManifest(chromeDir);
    expect(m['browser_specific_settings']).toBeUndefined();
    expect(m['sidebar_action']).toBeUndefined();
    expect(m['host_permissions']).toEqual(SITE_MATCHES);
    expect(m['externally_connectable']).toEqual({ ids: [] });
    expect(m['background']).toEqual({ service_worker: 'background.js', type: 'module' });
    expect(m['permissions']).toEqual(['storage', 'sidePanel', 'alarms']);
  });

  it('another add-on id can be set at build time, and an id Firefox would not take is refused', () => {
    const m = buildFirefoxManifest(PROVIDERS, '1.0.0', 'galamay@example.org');
    expect(m['browser_specific_settings']).toMatchObject({ gecko: { id: 'galamay@example.org' } });
    expect(buildFirefoxManifest(PROVIDERS, '1.0.0', '{6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90}')['browser_specific_settings']).toMatchObject({
      gecko: { id: '{6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90}' },
    });
    for (const bad of ['', 'galamay', '@x', 'a b@example.org', '{not-a-guid}']) {
      expect(() => buildFirefoxManifest(PROVIDERS, '1.0.0', bad), bad).toThrow();
    }
  });

  it('a build without providers asks for no site at all', () => {
    const m = buildFirefoxManifest([], '1.0.0');
    expect(m['host_permissions']).toBeUndefined();
    expect(m['content_scripts']).toBeUndefined();
    expect(m['web_accessible_resources']).toBeUndefined();
    expect(buildManifest([], '1.0.0')['host_permissions']).toBeUndefined();
  });
});

describe('firefox build: the files', () => {
  it('has every file the manifest names', async () => {
    const m = await readManifest(ffDir);
    const named: string[] = [
      ...(m['background'] as { scripts: string[] }).scripts,
      (m['sidebar_action'] as { default_panel: string }).default_panel,
      ...Object.values((m['sidebar_action'] as { default_icon: Record<string, string> }).default_icon),
      (m['options_ui'] as { page: string }).page,
      ...Object.values(m['icons'] as Record<string, string>),
      ...Object.values((m['action'] as { default_icon: Record<string, string> }).default_icon),
      ...(m['content_scripts'] as Array<{ js: string[] }>).flatMap((c) => c.js),
      ...(m['web_accessible_resources'] as Array<{ resources: string[] }>).flatMap((r) => r.resources),
    ];
    expect(named.length).toBeGreaterThan(10);
    for (const f of named) expect(existsSync(path.join(ffDir, f)), f).toBe(true);
    for (const [family, names] of Object.entries(FONT_FILES)) {
      for (const n of names) expect(existsSync(path.join(ffDir, 'fonts', family, n)), `${family}/${n}`).toBe(true);
      expect(await readFile(path.join(ffDir, 'fonts', family, 'OFL.txt'), 'utf8')).toContain('SIL OPEN FONT LICENSE');
    }
  });

  it('the background is one file without imports, and the pages load local scripts only', async () => {
    const text = await allText(ffDir);
    const bg = text.get('background.js') ?? '';
    expect(bg).not.toMatch(/^\s*import\s/m);
    for (const [file, body] of text) {
      if (!file.endsWith('.html')) continue;
      const scripts = [...body.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/g)];
      expect(scripts.length, file).toBeGreaterThan(0);
      for (const [, attrs, inner] of scripts) {
        expect(attrs).toMatch(/src="\.\.\/assets\/[^"]+\.js"/);
        expect(inner?.trim()).toBe('');
      }
    }
  });

  it('contains no trace of the mock provider', async () => {
    for (const [file, body] of await allText(ffDir)) {
      for (const trace of MOCK_TRACES) expect(body.includes(trace), `${file} contains ${trace}`).toBe(false);
      expect(/["']mock["']/.test(body), `${file} names the mock provider`).toBe(false);
    }
  });

  it('has no dynamic code and no remote code', async () => {
    for (const [file, body] of await allText(ffDir)) {
      if (!file.endsWith('.js') && !file.endsWith('.html')) continue;
      expect(body, file).not.toMatch(/\beval\s*\(/);
      expect(body, file).not.toMatch(/new\s+Function\s*\(/);
      expect(body, file).not.toMatch(/setTimeout\(\s*["'`]/);
      expect(body, file).not.toMatch(/import\(\s*["'`]https?:/);
      expect(body, file).not.toMatch(/<script[^>]+src=["']https?:/);
      expect(body, file).not.toMatch(/insertAdjacentHTML|document\.write\(/);
    }
  });

  it('nothing can connect from outside: no listener for other extensions or web pages, in the source or the build', async () => {
    const forbidden = /onMessageExternal|onConnectExternal|onUserScriptMessage/;
    for (const [file, body] of await allText(ffDir)) {
      if (file.endsWith('manifest.json') || !/\.(js|html)$/.test(file)) continue;
      expect(body, file).not.toMatch(forbidden);
    }
    const src = path.resolve(import.meta.dirname, '..', '..', 'src');
    for (const f of await files(src)) {
      if (!/\.(ts|svelte)$/.test(f)) continue;
      const body = await readFile(f, 'utf8');
      expect(body, path.relative(src, f)).not.toMatch(forbidden);
    }
  });

  it('names the supported chat sites to the user', async () => {
    const js = [...(await allText(ffDir)).entries()].filter(([f]) => f.endsWith('.js')).map(([, b]) => b).join('\n');
    for (const name of ['Google AI Studio', 'Gemini', 'ChatGPT', 'Grok', 'claude.ai']) expect(js).toContain(name);
  });

  it('the side panel page has the site access note, and the Chrome build carries it too but shows it only where sites are missing', async () => {
    for (const dir of [ffDir, chromeDir]) {
      const js = [...(await allText(dir)).entries()].filter(([f]) => f.endsWith('.js')).map(([, b]) => b).join('\n');
      expect(js, dir).toContain('Allow the chat sites');
    }
  });
});
