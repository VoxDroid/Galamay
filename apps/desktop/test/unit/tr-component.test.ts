// @vitest-environment jsdom
// A sentence with something drawn in it, with a count: English and a language with more than two forms.
import { createRawSnippet, mount, unmount } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import Tr from '../../src/generated/i18n/Tr.svelte';
import { setLanguage } from '../../src/generated/i18n/tr.ts';

const name = createRawSnippet((words: () => string) => ({ render: () => `<b>${words()}</b>` }));

const shown = async (props: { text: string; n?: number; one?: string }): Promise<[whole: string, place: string]> => {
  const target = document.createElement('p');
  const drawn = mount(Tr, { target, props: { ...props, name } });
  const words: [string, string] = [target.textContent, target.querySelector('b')?.textContent ?? ''];
  await unmount(drawn);
  return words;
};

const TEXT = '{n} files wait in <name>Downloads</name>.';
const ONE = '{n} file waits in <name>Downloads</name>.';

afterEach(() => {
  setLanguage('en', {}, []);
});

describe('a sentence with a place and a count', () => {
  it('takes the singular for one and the plural for the rest', async () => {
    expect(await shown({ text: TEXT, n: 1, one: ONE })).toEqual(['1 file waits in Downloads.', 'Downloads']);
    expect(await shown({ text: TEXT, n: 3, one: ONE })).toEqual(['3 files wait in Downloads.', 'Downloads']);
  });

  it('keeps its one form when it has no singular', async () => {
    expect(await shown({ text: 'Files: {n}, in <name>Downloads</name>', n: 1 })).toEqual(['Files: 1, in Downloads', 'Downloads']);
  });

  it('takes the form of the language, and draws the place where the translation has it', async () => {
    setLanguage('pl', { [TEXT]: ['W <name>Pobrane</name> czeka {n} plik.', 'W <name>Pobrane</name> czekają {n} pliki.', 'W <name>Pobrane</name> czeka {n} plików.'] }, []);
    expect(await shown({ text: TEXT, n: 1, one: ONE })).toEqual(['W Pobrane czeka 1 plik.', 'Pobrane']);
    expect(await shown({ text: TEXT, n: 3, one: ONE })).toEqual(['W Pobrane czekają 3 pliki.', 'Pobrane']);
    expect(await shown({ text: TEXT, n: 5, one: ONE })).toEqual(['W Pobrane czeka 5 plików.', 'Pobrane']);
  });
});
