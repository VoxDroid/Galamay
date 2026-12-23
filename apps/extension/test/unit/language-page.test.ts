// @vitest-environment jsdom
/**
 * The language of the extension's own pages: taken from the app, set before
 * anything is drawn, and the page loaded again when the app changes it,
 * after what the page has to keep was kept.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { LANGUAGE_KEY, contentTexts, onLanguageReload, startPageLanguage, wantedLanguage } from '../../src/shared/language.ts';
import { setLanguage, tr } from '../../src/generated/i18n/tr.ts';

type Changed = (changes: Record<string, unknown>, area: string) => void;

function browser(kept: string) {
  const stored: Record<string, unknown> = { [LANGUAGE_KEY]: kept };
  const listeners: Changed[] = [];
  const log: string[] = [];
  vi.stubGlobal('chrome', {
    storage: {
      local: { get: () => Promise.resolve({ ...stored }) },
      onChanged: { addListener: (l: Changed) => void listeners.push(l) },
    },
    runtime: { getURL: (path: string) => `chrome-extension://x/${path}` },
  });
  vi.stubGlobal('fetch', (url: string) => {
    log.push(`read ${url}`);
    return Promise.resolve({ json: () => Promise.resolve({ Stop: 'Halt' }) });
  });
  vi.stubGlobal('location', { reload: () => void log.push('reload') });
  return {
    log,
    /** The app names `code`, and storage tells the page. */
    async name(code: string, area = 'local', key = LANGUAGE_KEY): Promise<void> {
      stored[LANGUAGE_KEY] = code;
      for (const l of listeners) l({ [key]: {} }, area);
      await vi.advanceTimersByTimeAsync(0);
    },
  };
}

afterEach(() => {
  onLanguageReload(() => Promise.resolve());
  setLanguage('en', {});
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('the language of a page', () => {
  it('is loaded before the page draws', async () => {
    const b = browser('de');
    await startPageLanguage();
    expect(b.log).toEqual(['read chrome-extension://x/locales/de.json']);
    expect(tr('Stop')).toBe('Halt');
    expect(document.documentElement.lang).toBe('de');
  });

  it('loads the page again when the app changes it, once the page has kept what it must', async () => {
    vi.useFakeTimers();
    const b = browser('de');
    await startPageLanguage();
    let kept!: () => void;
    onLanguageReload(
      () =>
        new Promise<void>((done) => {
          kept = done;
        }),
    );
    b.log.length = 0;
    await b.name('fr');
    expect(b.log).toEqual([]);
    kept();
    await vi.advanceTimersByTimeAsync(0);
    expect(b.log).toEqual(['reload']);
  });

  it('loads it again also when keeping failed', async () => {
    vi.useFakeTimers();
    const b = browser('de');
    await startPageLanguage();
    onLanguageReload(() => Promise.reject(new Error('full')));
    b.log.length = 0;
    await b.name('fr');
    expect(b.log).toEqual(['reload']);
  });

  it('loads it again at once on a page that has nothing to keep', async () => {
    vi.useFakeTimers();
    vi.resetModules();
    const fresh = await import('../../src/shared/language.ts');
    const b = browser('de');
    await fresh.startPageLanguage();
    b.log.length = 0;
    await b.name('fr');
    expect(b.log).toEqual(['reload']);
  });

  it('is English where neither the app nor the browser names one Galamay has', async () => {
    browser('tlh');
    vi.stubGlobal('navigator', { languages: ['tlh'] });
    expect(await wantedLanguage()).toBe('en');
  });

  it('gives the chip no texts, so English, when the file cannot be read', async () => {
    browser('de');
    vi.stubGlobal('fetch', () => Promise.reject(new Error('gone')));
    expect(await contentTexts('de')).toEqual({});
  });

  it('stays as it is for the same language, another key or another storage', async () => {
    vi.useFakeTimers();
    const b = browser('de');
    await startPageLanguage();
    b.log.length = 0;
    await b.name('de');
    await b.name('fr', 'session');
    await b.name('fr', 'local', 'other');
    expect(b.log).toEqual([]);
  });
});
