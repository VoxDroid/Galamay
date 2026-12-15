/**
 * The engine's additive fields (fixtures chat_title, chat_ready.named) and
 * `client_info`: the browser named in `client_info` (never in `hello`), a
 * conversation's title read from the page's title, and the limits on them.
 */
import { describe, expect, it } from 'vitest';
import { clientInfo, titleFrom } from '../../src/shared/client.ts';
import { validateExtensionMessage } from '../../src/shared/validate.ts';
import { PROVIDERS } from '../../src/providers/registry.dev.ts';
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
