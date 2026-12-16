/**
 * The tolerant match of a page's text against the text that was sent
 * (src/shared/own-text.ts): the last resort after the normal rule.
 */
import { describe, expect, it } from 'vitest';
import {
  LOOSE_CUT_MARGIN,
  LOOSE_HIT_SHARE,
  LOOSE_LENGTH_MAX,
  LOOSE_LENGTH_MIN,
  LOOSE_LINE_MIN,
  LOOSE_MIN_KEY,
  LOOSE_SENT_MAX,
  lettersKey,
  looksLikeSent,
} from '../../src/shared/own-text.ts';

/** Made-up lines, each with well over 12 letters, none the same. */
function lineN(i: number): string {
  const words = ['amber', 'basalt', 'cobalt', 'dune', 'ember', 'fjord', 'garnet', 'harbor', 'indigo', 'juniper'];
  return `${words[i % 10] ?? 'word'} stays near the ${words[(i * 3 + 1) % 10] ?? 'word'} number ${i}`;
}

function sentOf(lines: number): string {
  return Array.from({ length: lines }, (_, i) => lineN(i)).join('\n');
}

describe('the constants', () => {
  it('are the ones the rule is written with', () => {
    expect(LOOSE_MIN_KEY).toBe(200);
    expect(LOOSE_LINE_MIN).toBe(12);
    expect(LOOSE_HIT_SHARE).toBe(0.85);
    expect(LOOSE_LENGTH_MIN).toBe(0.6);
    expect(LOOSE_LENGTH_MAX).toBe(1.4);
    expect(LOOSE_SENT_MAX).toBe(400_000);
    expect(LOOSE_CUT_MARGIN).toBe(1.1);
  });
});

describe('lettersKey', () => {
  it('keeps the letters and digits of any script, in lower case, and nothing else', () => {
    expect(lettersKey('- A *B*  c_d 12\n`x`, Éà 日本!')).toBe('abcd12xéà日本');
  });

  it('puts a decomposed letter and the composed one together', () => {
    expect(lettersKey('é')).toBe(lettersKey('é'));
  });
});

describe('looksLikeSent: what it takes', () => {
  const sent = sentOf(14);

  it('the same text matches', () => {
    expect(lettersKey(sent).length).toBeGreaterThan(LOOSE_MIN_KEY);
    expect(looksLikeSent(sent, sent)).toBe(true);
  });

  it('punctuation, markers and white space may differ', () => {
    const page = sent
      .split('\n')
      .map((l) => `- ${l.toUpperCase()}.`)
      .join(' ');
    expect(looksLikeSent(page, sent)).toBe(true);
  });

  it('fence lines, a label word and a button word added do not matter', () => {
    const lines = sent.split('\n');
    const page = [...lines.slice(0, 7), 'Galamay', 'Copy code', ...lines.slice(7)].join('\n');
    expect(looksLikeSent(page, sent)).toBe(true);
  });

  it('a short text is never matched this way, even when it is the same', () => {
    const short = sentOf(3);
    expect(lettersKey(short).length).toBeLessThan(LOOSE_MIN_KEY);
    expect(looksLikeSent(short, short)).toBe(false);
    // Either one being short is enough.
    expect(looksLikeSent(sent, short)).toBe(false);
    expect(looksLikeSent(short, sent)).toBe(false);
  });

  it('a text made of the same words in another order does not match', () => {
    const lines = sent.split('\n');
    const page = [...lines].reverse().join('\n');
    expect(looksLikeSent(page, sent)).toBe(false);
  });

  it('a text that lacks too many lines does not match, and one that lacks a few does', () => {
    const lines = sent.split('\n');
    // 14 lines of about the same length: dropping 1 keeps about 93 percent, dropping 3 about 79.
    expect(looksLikeSent(lines.filter((_, i) => i !== 5).join('\n'), sent)).toBe(true);
    expect(looksLikeSent(lines.filter((_, i) => i !== 2 && i !== 6 && i !== 10).join('\n'), sent)).toBe(false);
  });

  it('a page text much longer than the sent one does not match', () => {
    const lines = sent.split('\n');
    const extra = Array.from({ length: 12 }, (_, i) => `unrelated filler words number ${i} repeated here`);
    expect(looksLikeSent([...lines, ...extra].join('\n'), sent)).toBe(false);
  });

  it('a page text much shorter than the sent one does not match, even when what it has is all there', () => {
    const big = sentOf(40);
    const page = big.split('\n').slice(0, 20).join('\n');
    // Half of the lines, in order: 100 percent of its own, but only half of the sent key.
    expect(lettersKey(page).length / lettersKey(big).length).toBeLessThan(LOOSE_LENGTH_MIN);
    expect(looksLikeSent(page, big)).toBe(false);
  });

  it('lines shorter than 12 letters and digits are not counted', () => {
    const lines = sentOf(14).split('\n');
    const withShort = lines.flatMap((l, i) => (i % 2 === 0 ? [l, 'ok - x'] : [l])).join('\n');
    // The page keeps only the long lines: the short ones are not looked for.
    expect(looksLikeSent(lines.join('\n'), withShort)).toBe(true);
  });

  it('a text with no counted line at all does not match', () => {
    const odd = Array.from({ length: 60 }, () => 'abc def').join('\n');
    expect(lettersKey(odd).length).toBeGreaterThan(LOOSE_MIN_KEY);
    expect(looksLikeSent(odd, odd)).toBe(false);
  });

  it('a sent text with a key over 400,000 is refused', () => {
    const line = 'abcdefghijklmnop'.repeat(2);
    const big = Array.from({ length: Math.ceil((LOOSE_SENT_MAX + 1) / line.length) }, () => line).join('\n');
    expect(lettersKey(big).length).toBeGreaterThan(LOOSE_SENT_MAX);
    expect(looksLikeSent(big, big)).toBe(false);
  });

  it('is quick on a long text of lines that are not found', () => {
    const sentLines = Array.from({ length: 4000 }, (_, i) => `sentline${String(i).padStart(5, '0')}xyz`).join('\n');
    const pageLines = Array.from({ length: 4000 }, (_, i) => `pageline${String(i).padStart(5, '0')}xyz`).join('\n');
    const t = Date.now();
    expect(looksLikeSent(pageLines, sentLines)).toBe(false);
    expect(Date.now() - t).toBeLessThan(2000);
  });
});

describe('looksLikeSent: a cut message', () => {
  const sent = sentOf(40);
  const lines = sent.split('\n');

  it('the start of the text, cut in the middle of a word, matches only as a cut message', () => {
    const half = lines.slice(0, 20).join('\n');
    const page = `${half}\n${lineN(20).slice(0, 9)}`;
    expect(looksLikeSent(page, sent)).toBe(false);
    expect(looksLikeSent(page, sent, { cut: true })).toBe(true);
  });

  it('only the sent lines that fall within the page text (plus 10 percent) are counted', () => {
    const page = lines.slice(0, 10).join('\n');
    expect(looksLikeSent(page, sent, { cut: true })).toBe(true);
    // The start is another text: the lines in the window are not found.
    const other = Array.from({ length: 10 }, (_, i) => `a completely different sentence about nothing at all ${i}`).join('\n');
    expect(looksLikeSent(other, sent, { cut: true })).toBe(false);
  });

  it('the lines found must make up most of the page text: a first line and much else is not that message', () => {
    const page = `${lines[0] ?? ''}\n${Array.from({ length: 30 }, (_, i) => `an unrelated line of filler words number ${i}`).join('\n')}`;
    expect(looksLikeSent(page, sent, { cut: true })).toBe(false);
  });

  it('a cut message still has to hold 200 letters and digits', () => {
    expect(looksLikeSent(lines.slice(0, 3).join('\n'), sent, { cut: true })).toBe(false);
  });

  it('the page text may not be longer than 140 percent of the sent one', () => {
    const page = `${sent}\n${sentOf(30)}`;
    expect(looksLikeSent(page, sent, { cut: true })).toBe(false);
  });
});
