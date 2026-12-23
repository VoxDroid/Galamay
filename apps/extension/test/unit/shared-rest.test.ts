/**
 * What is left of the shared parts, the manifest and the site descriptions:
 * a message to type that names its session, a language file with a text left
 * empty, a site design with nothing to drop, and what the manifest asks the
 * browser for, or refuses to ask.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { buildFirefoxManifest, buildManifest, PATHS, warMatches } from '../../src/manifest.ts';
import { specForVariant, type ProviderSpec } from '../../src/providers/spec.ts';
import { parseBgToContent } from '../../src/shared/internal.ts';
import { contentTexts } from '../../src/shared/language.ts';

afterEach(() => {
  vi.unstubAllGlobals();
});

function site(over: Partial<ProviderSpec> = {}): ProviderSpec {
  return {
    id: 'plain',
    name: 'Plain',
    matches: ['https://plain.example/*'],
    origins: ['https://plain.example'],
    paths: '^/$',
    newChatUrl: 'https://plain.example/',
    composer: { selector: 'textarea', kind: 'textarea', insert: [{ via: 'value' }] },
    attach: 'generic',
    sendButton: 'button.send',
    stopButton: 'button.stop',
    messageList: '#list',
    userMessage: '.user',
    assistantMessage: '.reply',
    states: {},
    extract: 'markdown',
    settleMs: 1000,
    stallMs: 600_000,
    ...over,
  };
}

describe('a text to type that names its session', () => {
  const send = { k: 'send_text', rid: 'r', key: 'k', text: 't' };

  it('keeps the session, so the page types it only for that one', () => {
    expect(parseBgToContent({ ...send, session: 's'.repeat(128) })).toEqual({ ...send, session: 's'.repeat(128) });
  });

  it('is refused whole when the session is not one', () => {
    expect(parseBgToContent({ ...send, session: 's'.repeat(129) })).toBeNull();
    expect(parseBgToContent({ ...send, session: 7 })).toBeNull();
  });
});

describe("a chat page's texts", () => {
  it('shows the English words for a text the language file leaves empty, and leaves out what it lacks', async () => {
    vi.stubGlobal('chrome', { runtime: { getURL: (path: string) => `chrome-extension://ext/${path}` } });
    vi.stubGlobal('fetch', () => Promise.resolve(new Response(JSON.stringify({ paused: null, running: 'laeuft', unrelated: 'x' }))));
    expect(await contentTexts('de')).toEqual({ paused: 'paused', running: 'laeuft' });
  });
});

describe('a site design that drops nothing', () => {
  it('lays its fields over the base, keeps the rest, and has no designs of its own', () => {
    const base = site({ assistantContent: '.answer', variants: [{ id: 'new', when: '.new', spec: { sendButton: 'button.new' } }] });
    const got = specForVariant(base, base.variants?.[0] ?? null);
    expect(got.sendButton).toBe('button.new');
    expect(got.assistantContent).toBe('.answer');
    expect('variants' in got).toBe(false);
    expect(base.variants).toHaveLength(1);
  });
});

describe('what the manifest asks the browser for', () => {
  const redrawn = { block: '.box', redrawn: { editor: '.e', writing: '.w', fromPage: true } };
  const scripts = (m: Record<string, unknown>): Array<{ matches: string[]; js: string[]; world?: string }> =>
    (m['content_scripts'] ?? []) as Array<{ matches: string[]; js: string[]; world?: string }>;

  it("runs a script in the page's own world only on the sites that need one", () => {
    const needs = site({ id: 'redraws', matches: ['https://redraws.example/*'], codeBlock: redrawn });
    for (const build of [buildManifest, buildFirefoxManifest]) {
      const inPage = scripts(build([site(), needs], '1.0.0')).filter((s) => s.world === 'MAIN');
      expect(inPage).toEqual([{ matches: ['https://redraws.example/*'], js: [PATHS.pageCode], run_at: 'document_start', all_frames: false, world: 'MAIN' }]);
      expect(scripts(build([site()], '1.0.0')).some((s) => s.world !== undefined)).toBe(false);
    }
  });

  it('asks for no site at all in a build without sites', () => {
    for (const build of [buildManifest, buildFirefoxManifest]) {
      const m = build([], '1.0.0');
      expect(m).not.toHaveProperty('content_scripts');
      expect(m).not.toHaveProperty('web_accessible_resources');
      expect(m).not.toHaveProperty('host_permissions');
    }
  });

  it('is not built for a site pattern that reaches further than one site', () => {
    for (const broad of ['<all_urls>', 'https://*/*', '*://*.example/*']) {
      expect(() => buildManifest([site({ matches: [broad] })], '1.0.0'), broad).toThrow('broad match pattern');
    }
  });

  it('is not built for a pattern it cannot take one origin from', () => {
    for (const bad of ['https://*.plain.example/*', 'file:///plain/*']) {
      expect(() => warMatches([bad]), bad).toThrow('cannot derive an origin');
      expect(() => buildManifest([site({ matches: [bad] })], '1.0.0'), bad).toThrow(/origin|broad/);
    }
  });
});
