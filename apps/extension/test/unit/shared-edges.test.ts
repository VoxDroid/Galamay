/**
 * The smaller shared parts where an input is missing or damaged: what the
 * user is then told, which tab is offered, what goes to the app, and what the
 * key exchange refuses.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { appErrorWords, modeErrorWords, partRefusedWords } from '../../src/shared/app-error-words.ts';
import { pagesFile, shownAddress, tabChoices } from '../../src/shared/attach-page.ts';
import { LABELS, ascii, proof, sameBytes } from '../../src/shared/auth.ts';
import { isAutomatic, AUTOMATIC_LINES } from '../../src/shared/automatic.ts';
import { createBrowserApi } from '../../src/shared/browser.ts';
import { titleFrom } from '../../src/shared/client.ts';
import { CPaceParty, DSI, channelId, generatorString, lvCat, type PairingInputs } from '../../src/shared/cpace.ts';
import { INSTRUCTIONS_START } from '../../src/shared/internal.ts';
import { codeFromPage } from '../../src/shared/page-code.ts';
import { pairFailureWords } from '../../src/shared/pairing-words.ts';
import { fillPrompt } from '../../src/shared/prompts.ts';
import { siteOriginOk } from '../../src/shared/sites.ts';

afterEach(() => {
  vi.restoreAllMocks();
  vi.doUnmock('@noble/curves/ed25519.js');
  vi.resetModules();
});

describe('the words for what the app refused', () => {
  it('names no mode as in force when none is known', () => {
    for (const code of ['mode_refused', 'busy', 'other']) {
      const words = modeErrorWords(code, null);
      expect(words).toContain('The mode did not change.');
      expect(words).not.toContain('still');
      expect(words).not.toContain('{');
    }
    expect(modeErrorWords('mode_refused', 'manual')).toContain('still');
  });

  it('says that only a part was refused, after why', () => {
    expect(partRefusedWords('The request changed.')).toBe('The request changed. This is about the changes that ask again. Your answer to the others was sent.');
  });

  it('gives no empty brackets for a problem the app does not describe', () => {
    expect(appErrorWords('internal', '')).toBe('it had a problem.');
    expect(appErrorWords('internal', 'disk full')).toBe('it had a problem (disk full).');
  });

  it('says pairing failed also when the app gave no words of its own', () => {
    expect(pairFailureWords('error')).toBe('Pairing did not complete because of an error.');
    const notSaved = pairFailureWords('not_saved');
    expect(notSaved).toContain('could not save the pairing');
    expect(notSaved).not.toContain('{');
    // What is already the whole sentence is not put into it a second time.
    expect(pairFailureWords('not_saved', undefined, notSaved)).toBe(notSaved);
  });
});

describe('a tab offered for "Attach a page"', () => {
  it('leaves out a tab whose address cannot be read, and names one without a title by its host', () => {
    const tabs = tabChoices(
      [
        { id: 1, url: 'https://', title: 'broken' },
        { id: 2, url: 'https://news.example.org/a' },
      ],
      [],
    );
    expect(tabs.map((t) => [t.id, t.title])).toEqual([[2, 'news.example.org']]);
  });

  it('counts a chat site with a port in its pattern only on that port', () => {
    const tabs = tabChoices(
      [
        { id: 1, url: 'http://127.0.0.1:8000/chat', title: 'the chat' },
        { id: 2, url: 'http://127.0.0.1:9000/docs', title: 'own docs' },
      ],
      ['http://127.0.0.1:8000/*'],
    );
    expect(tabs.map((t) => t.id)).toEqual([2]);
  });

  it('shows nothing for an address that is none', () => {
    expect(shownAddress('not an address')).toBe('');
  });

  it('names the file of one page without a host simply', () => {
    const one = pagesFile([{ title: 't', address: '', text: 'x', cut: false }], 'm');
    expect(one.name).toBe('page.txt');
  });
});

describe('a title, a message and a prompt', () => {
  it('keeps the title when the rule for its tail is broken', () => {
    expect(titleFrom('Plan the trip - Chat', ['Chat'], { titleTail: '(' })).toBe('Plan the trip');
  });

  it('is not taken for a message the app sent when the instruction block is not closed', () => {
    expect(isAutomatic(`${INSTRUCTIONS_START}\n${AUTOMATIC_LINES[0]}`)).toBe(false);
    expect(isAutomatic(AUTOMATIC_LINES[0])).toBe(true);
  });

  it('is the prompt alone when the user added nothing', () => {
    expect(fillPrompt({ name: 'a', text: ' Look again. ' }, '  ')).toBe('Look again.');
    expect(fillPrompt({ name: 'a', text: 'Look again.' }, 'closely')).toBe('Look again.\n\nclosely');
  });

  it('refuses a site address too long to be opened', () => {
    expect(siteOriginOk(`https://${'a'.repeat(300)}.example`)).toBe(false);
    expect(siteOriginOk('https://chat.example')).toBe(true);
  });
});

describe('the code of a box from the page', () => {
  const props = (text: string) => ({ memoizedProps: { token: { type: 'code', text } } });

  it('is taken from the drawing before when the shown one has none yet', () => {
    const box = { matches: () => true, __reactFiber$a: { memoizedProps: {}, alternate: props('const a = 1;') } };
    expect(codeFromPage(box as unknown as Element)).toBe('const a = 1;');
  });
});

describe('outside an extension', () => {
  it('knows no own origin and no sites, and asks for none', async () => {
    const api = createBrowserApi({});
    expect(api.hostOrigins()).toEqual([]);
    await expect(api.missingHostOrigins()).resolves.toEqual([]);
    await expect(api.requestHostOrigins(['https://chat.example/*'])).resolves.toBe(false);
    expect(() => api.ownOrigin()).toThrow();
  });

  it('does not make up an origin where the browser gives no address', () => {
    expect(() => createBrowserApi({ chrome: {} }).ownOrigin()).toThrow(/origin/);
  });
});

describe('the key exchange', () => {
  const inputs: PairingInputs = { code: '482913', origin: 'chrome-extension://abc', port: 47615, ne: new Uint8Array(32).fill(1), ng: new Uint8Array(32).fill(2) };

  it('takes no port that is none, so that a proof is never bound to another one', async () => {
    const key = new Uint8Array(32);
    for (const port of [-1, 65_536, 1.5]) {
      await expect(proof(key, LABELS.linkEngine, port, key, key)).rejects.toThrow(RangeError);
      expect(() => channelId(inputs.origin, port)).toThrow(RangeError);
    }
  });

  it('never takes a value and a shorter or longer one for the same', () => {
    expect(sameBytes(Uint8Array.of(1, 0), Uint8Array.of(1))).toBe(false);
    expect(sameBytes(Uint8Array.of(1), Uint8Array.of(1, 0))).toBe(false);
    expect(sameBytes(Uint8Array.of(1, 0), Uint8Array.of(1, 0))).toBe(true);
  });

  it('writes a long part with its length in two bytes, and pads nothing behind it', () => {
    const long = new Uint8Array(200).fill(7);
    expect(Array.from(lvCat([long]).slice(0, 2))).toEqual([0xc8, 0x01]);
    const ci = Uint8Array.of(1);
    const sid = Uint8Array.of(2);
    expect(generatorString(long, ci, sid)).toEqual(lvCat([ascii(DSI), long, new Uint8Array(0), ci, sid]));
  });

  it('refuses a scalar seed or a nonce of the wrong length', () => {
    expect(() => CPaceParty.withSeed('extension', inputs, new Uint8Array(32))).toThrow(RangeError);
    expect(() => CPaceParty.start('extension', { ...inputs, ne: new Uint8Array(31) })).toThrow(RangeError);
    expect(() => CPaceParty.start('extension', { ...inputs, ng: new Uint8Array(33) })).toThrow(RangeError);
  });

  it('ends the exchange when the shared point comes out as the identity', async () => {
    // No share of a group of prime order gives that; the check is the protocol's own and is kept.
    const theirs = CPaceParty.start('engine', inputs);
    vi.resetModules();
    vi.doMock('@noble/curves/ed25519.js', async (actual) => {
      const real = await actual<typeof import('@noble/curves/ed25519.js')>();
      const { Fn, BASE, ZERO } = real.ristretto255.Point;
      const Point = { Fn, BASE, ZERO, fromBytes: () => ({ is0: () => false, multiply: () => ZERO }) };
      return { ...real, ristretto255: { ...real.ristretto255, Point } };
    });
    const fresh = await import('../../src/shared/cpace.ts');
    expect(fresh.CPaceParty.start('extension', inputs).finish(theirs.share)).toBeNull();
    vi.doUnmock('@noble/curves/ed25519.js');
    vi.resetModules();
  });

  it('draws a scalar again when it comes out as zero', () => {
    // The first draw stays all zeros; the next ones are the system's own.
    const draw = vi.spyOn(crypto, 'getRandomValues').mockImplementationOnce((a) => a);
    const party = CPaceParty.start('extension', inputs);
    expect(draw).toHaveBeenCalledTimes(2);
    expect(party.share).toMatch(/^[A-Za-z0-9_-]{43}$/);
  });

  it('stops rather than going on with another generator when the library has no element derivation', async () => {
    vi.resetModules();
    vi.doMock('@noble/curves/ed25519.js', async (actual) => ({ ...(await actual<object>()), ristretto255_hasher: {} }));
    const fresh = await import('../../src/shared/cpace.ts');
    expect(() => fresh.CPaceParty.start('extension', inputs)).toThrow('derivation is missing');
  });
});
