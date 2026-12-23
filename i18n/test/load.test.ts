// Loading a language: one that cannot be had leaves English, and the page
// says which language it is in.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { isLanguage } from '../src/languages.ts';
import { loadLanguage } from '../src/load.ts';
import { language, setLanguage, tr } from '../src/tr.ts';

// Watched, and left to do its work: what it is given is what is being tested.
vi.mock('../src/tr.ts', { spy: true });

afterEach(() => {
  setLanguage('en', {});
  vi.unstubAllGlobals();
});

const german = { Open: 'Öffnen' };

describe('loading a language', () => {
  it('sets its texts and says so on the page', async () => {
    const page = { documentElement: { lang: '' } };
    vi.stubGlobal('document', page);
    const read = vi.fn(() => Promise.resolve(german));
    expect(await loadLanguage('de', read)).toBe('de');
    expect(read).toHaveBeenCalledWith('de');
    expect([language(), tr('Open'), page.documentElement.lang]).toEqual(['de', 'Öffnen', 'de']);
  });

  it('gives the engine\'s sentences with another language only', async () => {
    // Where there is no page (a worker), only the texts are set. The list itself is
    // written beside the copy an app gets (scripts/sync.ts), so here only its presence counts.
    const given = (): number => vi.mocked(setLanguage).mock.calls.at(-1)?.[2]?.length ?? -1;
    await loadLanguage('de', () => Promise.resolve(german));
    expect(given()).toBeGreaterThan(0);
    await loadLanguage('en', () => Promise.resolve(german));
    expect(given()).toBe(0);
  });

  it.each(['en', 'xx', '../de'])('reads no file for %s', async (code) => {
    const read = vi.fn(() => Promise.resolve(german));
    expect(await loadLanguage(code, read)).toBe('en');
    expect(read).not.toHaveBeenCalled();
    expect(tr('Open')).toBe('Open');
  });

  it('stays in English when the file cannot be read', async () => {
    setLanguage('de', german);
    expect(await loadLanguage('de', () => Promise.reject(new Error('gone')))).toBe('en');
    expect([language(), tr('Open')]).toEqual(['en', 'Open']);
  });

  it('takes only codes it speaks, written as it writes them', () => {
    expect(['de', 'pt-BR', 'pt-br', 'constructor', ''].map(isLanguage)).toEqual([true, true, false, false, false]);
  });
});
