/**
 * The engine's additive fields (fixtures chat_title, chat_ready.named) and
 * `client_info`: the browser named in `client_info` (never in `hello`), a
 * conversation's title read from the page's title, and the limits on them.
 */
import { describe, expect, it } from 'vitest';
import { clientInfo, pageTitle, titleFrom } from '../../src/shared/client.ts';
import { validateExtensionMessage } from '../../src/shared/validate.ts';
import { PROVIDERS } from '../../src/providers/registry.dev.ts';
import { claudeAiProvider } from '../../src/providers/claudeai.ts';
import { deepSeekProvider } from '../../src/providers/deepseek.ts';
import { kimiProvider } from '../../src/providers/kimi.ts';
import { mistralProvider } from '../../src/providers/mistral.ts';
import { openRouterProvider } from '../../src/providers/openrouter.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { TitleWatch } from '../../src/content/title.ts';
import { PROVIDER_ID_PATTERN } from '../../src/shared/protocol.ts';
import { parseContentMessage } from '../../src/shared/internal.ts';

const base = { v: 3, id: 'x1' };

describe('the browser in client_info', () => {
  it('Brave by its own marker, with the Chromium major version', () => {
    expect(
      clientInfo({
        brave: {},
        userAgentData: { brands: [{ brand: 'Not)A;Brand', version: '99' }, { brand: 'Chromium', version: '131' }], platform: 'Windows' },
      }),
    ).toEqual({ browser: 'Brave', browser_version: '131', platform: 'Windows' });
  });

  it('a named brand over Chromium, in short form; the filler brand is never taken', () => {
    const nav = (brand: string) => ({
      userAgentData: {
        brands: [
          { brand: 'Chromium', version: '132' },
          { brand: 'Not_A Brand', version: '24' },
          { brand, version: '132' },
        ],
        platform: 'macOS',
      },
    });
    expect(clientInfo(nav('Google Chrome'))).toEqual({ browser: 'Chrome', browser_version: '132', platform: 'macOS' });
    expect(clientInfo(nav('Microsoft Edge')).browser).toBe('Edge');
    expect(clientInfo(nav('Opera')).browser).toBe('Opera');
  });

  it('"Chromium" with the version from the user agent where the browser names no brand', () => {
    expect(clientInfo({ userAgent: 'Mozilla/5.0 (X11; Linux x86_64) Chrome/130.0.6723.91 Safari/537.36', platform: 'Linux x86_64' })).toEqual({
      browser: 'Chromium',
      browser_version: '130',
      platform: 'Linux x86_64',
    });
  });

  it('Firefox by its user agent, with its major version and a platform in plain words', () => {
    const ua = (os: string): string => `Mozilla/5.0 (${os}; rv:128.0) Gecko/20100101 Firefox/128.0`;
    expect(clientInfo({ userAgent: ua('Windows NT 10.0; Win64; x64'), platform: 'Win32' })).toEqual({ browser: 'Firefox', browser_version: '128', platform: 'Windows' });
    expect(clientInfo({ userAgent: ua('Macintosh; Intel Mac OS X 10.15'), platform: 'MacIntel' }).platform).toBe('macOS');
    expect(clientInfo({ userAgent: ua('X11; Linux x86_64'), platform: 'Linux x86_64' }).platform).toBe('Linux');
    expect(clientInfo({ userAgent: ua('X11; Linux x86_64') })).toEqual({ browser: 'Firefox', browser_version: '128' });
  });

  it('a Chromium browser with a Firefox word in its agent is not Firefox', () => {
    expect(clientInfo({ userAgent: 'Mozilla/5.0 Firefox/128.0', userAgentData: { brands: [{ brand: 'Google Chrome', version: '132' }], platform: 'Windows' } }).browser).toBe('Chrome');
  });

  it('leaves out a version or platform the browser does not give', () => {
    expect(clientInfo({})).toEqual({ browser: 'Chromium' });
  });

  it('fits the limits of client_info: 32, 16 and 16 characters', () => {
    const long = clientInfo({ userAgentData: { brands: [{ brand: 'B'.repeat(50), version: '1'.repeat(30) }], platform: 'P'.repeat(40) } });
    expect(long.browser).toHaveLength(32);
    expect(long.browser_version).toHaveLength(16);
    expect(long.platform).toHaveLength(16);
    expect(validateExtensionMessage({ ...base, type: 'client_info', ...long }).ok).toBe(true);
  });

  it('client_info is valid with its limits kept, and not past them', () => {
    const info = { ...base, type: 'client_info', browser: 'Brave', browser_version: '131', platform: 'Windows' };
    expect(validateExtensionMessage(info).ok).toBe(true);
    expect(validateExtensionMessage({ ...base, type: 'client_info', browser: 'Brave' }).ok).toBe(true);
    expect(validateExtensionMessage({ ...info, browser: 'B'.repeat(32) }).ok).toBe(true);
    expect(validateExtensionMessage({ ...info, browser: 'B'.repeat(33) }).ok).toBe(false);
    expect(validateExtensionMessage({ ...info, browser: '' }).ok).toBe(false);
    expect(validateExtensionMessage({ ...info, browser_version: '1'.repeat(17) }).ok).toBe(false);
    expect(validateExtensionMessage({ ...info, platform: 'P'.repeat(17) }).ok).toBe(false);
    expect(validateExtensionMessage({ ...base, type: 'client_info' }).ok).toBe(false);
  });

  it('hello names no browser: a client field is not carried', () => {
    const hello = { ...base, type: 'hello', nonce: 'YGFiY2RlZmdoaWprbG1ub3BxcnN0dXZ3eHl6e3x9fn8', ext_version: '0.1.0' };
    expect(validateExtensionMessage(hello).ok).toBe(true);
    // An older form of the message still validates, and the browser's name is dropped from it.
    const r = validateExtensionMessage({ ...hello, client: { browser: 'Brave', browser_version: '131', platform: 'Windows' } });
    expect(r.ok).toBe(true);
    if (r.ok) expect(Object.keys(r.value).sort()).toEqual(['ext_version', 'id', 'nonce', 'type', 'v']);
  });
});

describe('the conversation title', () => {
  it("takes the site's name off the end, and is empty when the title is only the site's name", () => {
    expect(titleFrom('Rename the photos by date - Claude', ['claude.ai', 'Claude'])).toBe('Rename the photos by date');
    expect(titleFrom('Rename the photos | Le Chat', ['Mistral Le Chat', 'Le Chat'])).toBe('Rename the photos');
    expect(titleFrom('Plan the trip – Google AI Studio', ['Google AI Studio'])).toBe('Plan the trip');
    expect(titleFrom('ChatGPT', ['ChatGPT'])).toBe('');
    // Gemini, as seen live: its title ends with "Google Gemini", not with the site's short name.
    expect(titleFrom('Rename the photos - Google Gemini', ['Gemini', 'Google Gemini'])).toBe('Rename the photos');
    expect(titleFrom('Google Gemini', ['Gemini', 'Google Gemini'])).toBe('');
    expect(titleFrom('  ', ['ChatGPT'])).toBe('');
    // A dash inside the title itself stays.
    expect(titleFrom('Fix the build - step 2', ['ChatGPT'])).toBe('Fix the build - step 2');
    expect(titleFrom('x'.repeat(200), ['ChatGPT'])).toHaveLength(120);
  });

  it("a title that is Galamay's own text is no title (Grok took the start of the first message for a while)", () => {
    expect(titleFrom('[galamay instructions] Galamay is connected to this chat', ['Grok'])).toBe('');
    expect(titleFrom('[galamay instructions] Galamay is connected to this chat - Grok', ['Grok'])).toBe('');
    expect(titleFrom('  [Galamay Results] done', ['Grok'])).toBe('');
    expect(titleFrom('[GALAMAY instructions]', ['Grok'])).toBe('');
    // Only the bracket tag with a space after it; a title that merely mentions the name stays.
    expect(titleFrom('Galamay setup notes - Grok', ['Grok'])).toBe('Galamay setup notes');
    expect(titleFrom('[galamayx] notes', ['Grok'])).toBe('[galamayx] notes');
    expect(titleFrom('Notes on [galamay instructions]', ['Grok'])).toBe('Notes on [galamay instructions]');
  });

  it('chat_title and chat_ready with provider_name and title, at their limits', () => {
    const ready = { ...base, type: 'chat_ready', tab: 1, provider: 'chatgpt', chat: 'c-1', state: 'ready' };
    expect(validateExtensionMessage({ ...ready, provider_name: 'ChatGPT', title: 't'.repeat(120) }).ok).toBe(true);
    expect(validateExtensionMessage({ ...ready, title: 't'.repeat(121) }).ok).toBe(false);
    expect(validateExtensionMessage({ ...ready, provider_name: '' }).ok).toBe(false);
    expect(validateExtensionMessage({ ...ready, provider_name: 'n'.repeat(65) }).ok).toBe(false);
    expect(validateExtensionMessage({ ...ready, provider: 'Chat_GPT' }).ok).toBe(false);
    expect(validateExtensionMessage({ ...ready, provider: 'a'.repeat(33) }).ok).toBe(false);
    const title = { ...base, type: 'chat_title', tab: 1, chat: 'c-1', title: '' };
    expect(validateExtensionMessage(title).ok).toBe(true);
    expect(validateExtensionMessage({ ...title, title: 't'.repeat(121) }).ok).toBe(false);
    expect(parseContentMessage({ k: 'title', title: 'Rename the photos' })).toEqual({ k: 'title', title: 'Rename the photos' });
    expect(parseContentMessage({ k: 'title', title: 't'.repeat(121) })).toBeNull();
  });

  it('every provider id, the mock ones included, is 1 to 32 of a-z 0-9 -', () => {
    expect(PROVIDERS.length).toBeGreaterThan(10);
    for (const p of PROVIDERS) expect(p.id).toMatch(PROVIDER_ID_PATTERN);
  });
});

describe('the site\'s own page names are no conversation title', () => {
  const names = (p: ProviderSpec): string[] => [p.name, ...(p.titleNames ?? [])];
  const rulesOf = (p: ProviderSpec) => ({ noTitle: p.noTitle, noTitlePattern: p.noTitlePattern });
  const titleOn = (p: ProviderSpec, doc: string): string => titleFrom(doc, names(p), rulesOf(p));

  it('names a spec lists exactly are no title, with or without the site\'s name after them, and in any case', () => {
    expect(titleOn(claudeAiProvider, 'New chat')).toBe('');
    expect(titleOn(claudeAiProvider, 'New chat - Claude')).toBe('');
    expect(titleOn(claudeAiProvider, 'new chat')).toBe('');
    expect(titleOn(deepSeekProvider, 'DeepSeek - Into the Unknown')).toBe('');
    expect(titleOn(openRouterProvider, 'AI Chat Playground - Compare AI Models Side by Side')).toBe('');
    expect(titleOn(mistralProvider, 'Vibe Work')).toBe('');
    expect(titleOn(mistralProvider, 'Vibe Work | Le Chat')).toBe('');
  });

  it('a real title that only holds such a name stays', () => {
    expect(titleOn(claudeAiProvider, 'Ideas for a new chat - Claude')).toBe('Ideas for a new chat');
    expect(titleOn(claudeAiProvider, 'New session - Claude')).toBe('');
    expect(titleOn(claudeAiProvider, 'New session plan - Claude')).toBe('New session plan');
    expect(titleOn(deepSeekProvider, 'Into the Unknown - DeepSeek')).toBe('Into the Unknown');
    expect(titleOn(mistralProvider, 'Vibe Work notes - Le Chat')).toBe('Vibe Work notes');
  });

  it('Kimi\'s page name is matched from its start, whatever its marketing tail says', () => {
    expect(titleOn(kimiProvider, 'Kimi AI Official Site | A tail that is written today')).toBe('');
    expect(titleOn(kimiProvider, 'Kimi AI Official Site | Another tail, much longer than the first one and with - dashes | in it')).toBe('');
    expect(titleOn(kimiProvider, 'kimi ai official site')).toBe('');
    expect(titleOn(kimiProvider, 'Kimi AI with K3.2 Flash | Cost-Efficient AI for Everyday Use')).toBe('');
    expect(titleOn(kimiProvider, 'Kimi AI with a small budget - Kimi')).toBe('Kimi AI with a small budget');
    // A chat that is called something else, and a title that only mentions the name later, stay.
    expect(titleOn(kimiProvider, 'Plan the trip - Kimi')).toBe('Plan the trip');
    expect(titleOn(kimiProvider, 'Notes on Kimi AI Official Site')).toBe('Notes on Kimi AI Official Site');
  });

  it('a pattern that does not compile counts as absent', () => {
    expect(titleFrom('Some chat', ['Grok'], { noTitlePattern: '([' })).toBe('Some chat');
  });

  it('a title equal to the site\'s name alone is no title', () => {
    for (const p of PROVIDERS) {
      for (const n of names(p)) expect(titleFrom(n, names(p), rulesOf(p)), `${p.id}: ${n}`).toBe('');
    }
    expect(titleOn(mistralProvider, 'Le Chat')).toBe('');
    expect(titleOn(claudeAiProvider, 'Claude')).toBe('');
  });

  it('no title is told while the address has no chat id, whatever the page is called', () => {
    const rules = rulesOf(claudeAiProvider);
    expect(pageTitle('Plan the trip - Claude', names(claudeAiProvider), rules, true, null)).toBe('');
    expect(pageTitle('Plan the trip - Claude', names(claudeAiProvider), rules, true, 'abc')).toBe('Plan the trip');
    // A site whose addresses carry no chat id at all is read as before.
    expect(pageTitle('Plan the trip - Claude', names(claudeAiProvider), rules, false, null)).toBe('Plan the trip');
    // The page name of a chat with an id is still no title.
    expect(pageTitle('DeepSeek - Into the Unknown', names(deepSeekProvider), rulesOf(deepSeekProvider), true, 'c1')).toBe('');
  });

  it('an empty title is still told, so an old wrong one is cleared', () => {
    const w = new TitleWatch();
    const names = ['DeepSeek'];
    const rules = rulesOf(deepSeekProvider);
    const told: string[] = [];
    // A title that stood for a while, then the page's own name comes back (a new chat, or the site renames the page).
    const pages: Array<[number, string]> = [[0, 'Plan the trip - DeepSeek'], [3000, 'DeepSeek - Into the Unknown']];
    for (let t = 0; t <= 8000; t += 500) {
      const page = [...pages].reverse().find(([from]) => t >= from)?.[1] ?? '';
      const x = w.look(titleFrom(page, names, rules), t);
      if (x !== null) told.push(x);
    }
    expect(told).toEqual(['Plan the trip', '']);
  });

  it('the spec lists are plain data: names are strings, and the pattern is one string that compiles', () => {
    for (const p of PROVIDERS) {
      for (const n of p.noTitle ?? []) expect(typeof n === 'string' && n.trim() !== '').toBe(true);
      if (p.noTitlePattern !== undefined) expect(() => new RegExp(p.noTitlePattern ?? '', 'i')).not.toThrow();
    }
  });
});
