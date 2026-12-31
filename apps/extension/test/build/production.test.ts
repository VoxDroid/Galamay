/**
 * Builds the production extension and proves from its files that:
 * - the mock provider (its origin, port, selectors, name) is nowhere in it;
 * - the manifest asks for no host access beyond the content script of the
 *   supported chat sites, whose match patterns are exactly the listed ones,
 *   and has a strict CSP;
 * - the bundle has no dynamic code (eval, new Function, string timers);
 * - only the chip font is web accessible, to those sites only, and the fonts
 *   ship with their licences.
 * It also checks that the development build does carry the mock, so the
 * first test cannot pass just because the search is broken.
 */
import { readdir, readFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { buildExtension } from '../../scripts/build.ts';
import { CSS_GLYPH_FILES, FONT_FILES } from '../../scripts/sync-assets.ts';
import { MOCK_CHAT_NOID_PORT, MOCK_CHAT_PORT } from '../../src/providers/mock.ts';
import { CHIP_FONT_PATH, CHIP_MARK_PATHS } from '../../src/shared/assets.ts';
import { tempDir } from '../run-root.ts';

const DESIGN_GLYPHS = path.resolve(import.meta.dirname, '..', '..', '..', '..', 'design', 'icons', 'out');

let prodDir = '';
let devDir = '';
let cleanup = (): void => undefined;

async function files(dir: string): Promise<string[]> {
  const out: string[] = [];
  for (const e of await readdir(dir, { withFileTypes: true, recursive: true })) {
    if (e.isFile()) out.push(path.join(e.parentPath, e.name));
  }
  return out;
}

/** Every text file of a build (fonts and icons are binary and left out). */
async function allText(dir: string): Promise<Map<string, string>> {
  const m = new Map<string, string>();
  for (const f of await files(dir)) {
    if (!/\.(js|css|html|json|txt|map)$/.test(f)) continue;
    m.set(path.relative(dir, f), await readFile(f, 'utf8'));
  }
  return m;
}

/** The match patterns of the supported chat sites, exactly (docs/providers.md). */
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
const MOCK_MATCHES = [`http://127.0.0.1:${MOCK_CHAT_PORT}/*`, `http://127.0.0.1:${MOCK_CHAT_NOID_PORT}/*`];

const MOCK_TRACES = [String(MOCK_CHAT_PORT), String(MOCK_CHAT_NOID_PORT), 'mock-noid', 'Mock chat', 'mock-chat', 'msg-actions', 'signin-required', 'captcha-challenge', 'mockProvider'];

beforeAll(async () => {
  const t = tempDir('build');
  cleanup = t.cleanup;
  prodDir = await buildExtension('production', path.join(t.dir, 'production'));
  devDir = await buildExtension('development', path.join(t.dir, 'development'));
}, 120_000);

afterAll(() => {
  cleanup();
});

describe('production build', () => {
  it('manifest: the content script and host access on exactly the supported chat sites, least permissions', async () => {
    const manifest = JSON.parse(await readFile(path.join(prodDir, 'manifest.json'), 'utf8')) as Record<string, unknown>;
    expect(manifest['manifest_version']).toBe(3);
    // The same sites the content script runs on, so the panel can read the address of a chat tab; no warning is added.
    expect(manifest['host_permissions']).toEqual(SITE_MATCHES);
    // Optional, for "Attach a page": asked at the click, one origin at a time, and given back.
    expect(manifest['optional_host_permissions']).toEqual(['http://*/*', 'https://*/*']);
    expect(manifest['optional_permissions']).toEqual(['tabs', 'scripting']);
    expect(manifest['content_scripts']).toEqual([{ matches: SITE_MATCHES, js: ['content.js'], run_at: 'document_start', all_frames: false }, PAGE_CODE]);
    expect(manifest['web_accessible_resources']).toEqual([
      { resources: [CHIP_FONT_PATH, CHIP_MARK_PATHS.x1, CHIP_MARK_PATHS.x2], matches: SITE_MATCHES, use_dynamic_url: true },
    ]);
    expect(manifest['permissions']).toEqual(['storage', 'sidePanel', 'alarms']);
    expect(manifest['externally_connectable']).toEqual({ ids: [] });
    expect(JSON.stringify(manifest)).not.toContain('<all_urls>');
    expect(JSON.stringify(manifest)).not.toMatch(/\*:\/\/\*/);
  });

  it('manifest: strict extension page CSP that only reaches the local link', async () => {
    const manifest = JSON.parse(await readFile(path.join(prodDir, 'manifest.json'), 'utf8')) as {
      content_security_policy: { extension_pages: string };
    };
    const csp = manifest.content_security_policy.extension_pages;
    expect(csp).toContain("default-src 'none'");
    expect(csp).toContain("script-src 'self';");
    expect(csp).toContain("object-src 'none'");
    expect(csp).toContain("require-trusted-types-for 'script'");
    expect(csp).not.toMatch(/unsafe-eval|unsafe-inline|wasm-unsafe-eval|https?:/);
    const connect = /connect-src ([^;]+)/.exec(csp)?.[1]?.trim().split(/\s+/) ?? [];
    expect(connect).toHaveLength(10);
    for (const c of connect) expect(c).toMatch(/^ws:\/\/127\.0\.0\.1:476(1[5-9]|2[0-4])$/);
  });

  it('contains no trace of the mock provider', async () => {
    const text = await allText(prodDir);
    for (const [file, body] of text) {
      for (const trace of MOCK_TRACES) {
        expect(body.includes(trace), `${file} contains ${trace}`).toBe(false);
      }
      expect(/["']mock["']/.test(body), `${file} names the mock provider`).toBe(false);
    }
  });

  it('the development build does contain the mock (the search above works)', async () => {
    const text = await allText(devDir);
    const all = [...text.values()].join('\n');
    expect(text.has('content.js')).toBe(true);
    for (const trace of [String(MOCK_CHAT_PORT), 'Mock chat', 'msg-actions']) expect(all).toContain(trace);
    const manifest = JSON.parse(text.get('manifest.json') ?? '{}') as { content_scripts?: Array<{ matches: string[] }> };
    expect(manifest.content_scripts?.[0]?.matches).toEqual([...MOCK_MATCHES, ...SITE_MATCHES]);
  });

  it('has no dynamic code and no remote code', async () => {
    const text = await allText(prodDir);
    for (const [file, body] of text) {
      if (!file.endsWith('.js') && !file.endsWith('.html')) continue;
      expect(body, file).not.toMatch(/\beval\s*\(/);
      expect(body, file).not.toMatch(/new\s+Function\s*\(/);
      expect(body, file).not.toMatch(/setTimeout\(\s*["'`]/);
      expect(body, file).not.toMatch(/import\(\s*["'`]https?:/);
      expect(body, file).not.toMatch(/<script[^>]+src=["']https?:/);
      expect(body, file).not.toMatch(/insertAdjacentHTML|document\.write\(/);
    }
  });

  it('extension pages load only local module scripts, no inline script', async () => {
    const text = await allText(prodDir);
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

  it('ships every font with its licence, and the icons the manifest names', async () => {
    for (const dir of [prodDir, devDir]) {
      for (const [family, names] of Object.entries(FONT_FILES)) {
        for (const n of names) expect(existsSync(path.join(dir, 'fonts', family, n)), `${family}/${n}`).toBe(true);
        expect(await readFile(path.join(dir, 'fonts', family, 'OFL.txt'), 'utf8')).toContain('SIL OPEN FONT LICENSE');
      }
      const manifest = JSON.parse(await readFile(path.join(dir, 'manifest.json'), 'utf8')) as {
        icons: Record<string, string>;
        action: { default_icon: Record<string, string> };
      };
      for (const icon of [...Object.values(manifest.icons), ...Object.values(manifest.action.default_icon)]) {
        expect(existsSync(path.join(dir, icon)), icon).toBe(true);
      }
      // The glyph files the pages' CSS draws, unchanged from design/icons/out.
      for (const g of CSS_GLYPH_FILES) {
        expect(await readFile(path.join(dir, 'glyphs', g), 'utf8'), g).toBe(await readFile(path.join(DESIGN_GLYPHS, g), 'utf8'));
      }
      // The pages load the fonts from the extension itself.
      const css = [...(await allText(dir)).entries()].filter(([f]) => f.endsWith('.css')).map(([, b]) => b).join('\n');
      expect(css).toMatch(/url\(['"]?\.\.\/fonts\/fraunces\/Fraunces-VF\.woff2['"]?\)/);
      expect(css).not.toMatch(/url\(['"]?https?:/);
    }
  });

  it('the development build exposes only the chip font and the 16 and 32 px mark, only to the provider origins, under a per-session URL', async () => {
    const manifest = JSON.parse(await readFile(path.join(devDir, 'manifest.json'), 'utf8')) as Record<string, unknown>;
    expect(manifest['web_accessible_resources']).toEqual([
      {
        resources: [CHIP_FONT_PATH, CHIP_MARK_PATHS.x1, CHIP_MARK_PATHS.x2],
        matches: [...MOCK_MATCHES, ...SITE_MATCHES],
        use_dynamic_url: true,
      },
    ]);
    for (const f of [CHIP_FONT_PATH, CHIP_MARK_PATHS.x1, CHIP_MARK_PATHS.x2]) expect(existsSync(path.join(devDir, f))).toBe(true);
  });

  it('names the supported chat sites to the user', async () => {
    const text = await allText(prodDir);
    const js = [...text.entries()].filter(([f]) => f.endsWith('.js')).map(([, b]) => b).join('\n');
    for (const name of ['Google AI Studio', 'Gemini', 'ChatGPT', 'Grok', 'claude.ai']) expect(js).toContain(name);
  });
});
