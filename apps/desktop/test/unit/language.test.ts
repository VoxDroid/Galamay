// The language of the window: which one it starts in, what the tray and the
// notifications are told, and what happens when it cannot be read.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { language, setLanguage } from '../../src/generated/i18n/tr.ts';
import { nativeWords, startLanguage } from '../../src/lib/language.ts';

const backend = (chosen: () => Promise<string | null>) => ({ language: chosen, useLanguage: vi.fn(() => Promise.resolve()) });

afterEach(() => {
  setLanguage('en', {}, []);
});

describe('the language the window starts in', () => {
  it('is the one the user chose', async () => {
    const b = backend(() => Promise.resolve('de'));
    expect(await startLanguage(b, ['fr-FR'])).toBe('de');
    expect(language()).toBe('de');
    expect(b.useLanguage).toHaveBeenCalledWith('de', expect.objectContaining({ modes: expect.any(Object) as unknown }));
  });

  it('is the first one of the system that Galamay has, and null is kept as the choice', async () => {
    const b = backend(() => Promise.resolve(null));
    expect(await startLanguage(b, ['sv-SE', 'pt-PT', 'de'])).toBeNull();
    expect(language()).toBe('pt-BR');
  });

  it('is English for a system in a language Galamay has not', async () => {
    const b = backend(() => Promise.resolve(null));
    await startLanguage(b, ['sv-SE', 'zh-TW']);
    expect(language()).toBe('en');
    expect(b.useLanguage).toHaveBeenCalledWith('en', null);
  });

  it('is English when it cannot be read, whatever the system says', async () => {
    const b = backend(() => Promise.reject(new Error('no')));
    expect(await startLanguage(b, ['de'])).toBe('en');
    expect(language()).toBe('en');
  });

  it('starts although the tray cannot be told', async () => {
    const b = { language: () => Promise.resolve('de'), useLanguage: () => Promise.reject(new Error('no')) };
    expect(await startLanguage(b, [])).toBe('de');
  });
});

describe('what the tray and the notifications are told', () => {
  it('is written out for each count, the last one for all above it', () => {
    const w = nativeWords();
    expect(w.waiting).toHaveLength(100);
    expect(w.waiting[0]).toBe('1 request waits for your answer.');
    expect(w.waiting[4]).toBe('5 requests wait for your answer.');
    expect(w.waiting[99]).toBe('99+ requests wait for your answer.');
  });
});
