// @vitest-environment jsdom
/**
 * The fold chip keeps the width of its words (2026-12-15: on claude.ai a
 * results message whose text was all hidden showed only the mark and Show,
 * because the site's bubble shrinks to fit its content and the label was
 * allowed to shrink). jsdom measures no layout, so this checks what can be
 * checked: the rules are in the stylesheet text, the chip's words are never
 * empty, and the chip of a request shares the same stylesheet.
 */
import { describe, expect, it } from 'vitest';
import { INSTRUCTIONS_LABEL, REQUEST_LABEL, RESULTS_LABEL, chipWords, foldStyles, requestLabel, resultsLabel } from '../../src/content/fold.ts';

/** The declarations of the last rule whose selector is `sel`, white space squeezed. */
function rule(css: string, sel: string): string {
  const at = css.lastIndexOf(`\n${sel} {`);
  expect(at, `rule ${sel}`).toBeGreaterThanOrEqual(0);
  return css.slice(at, css.indexOf('}', at)).replace(/\s+/g, ' ');
}

describe('the fold chip keeps its natural width', () => {
  const css = foldStyles();

  it('the host is as wide as its words, clamped only to the space the page has, and is no flex item to be shrunk', () => {
    const host = rule(`\n${css}`, ':host');
    expect(host).toContain('display: block !important');
    expect(host).toContain('width: max-content !important');
    expect(host).toContain('max-width: 100% !important');
    expect(host).toContain('flex: none !important');
  });

  it('the words do not wrap and do not shrink first; they are cut with an ellipsis only when the chip is clamped', () => {
    const word = rule(`\n${css}`, '.word');
    expect(word).toContain('white-space: nowrap');
    expect(word).toContain('flex: 0 1 auto');
    expect(word).toContain('overflow: hidden');
    expect(word).toContain('text-overflow: ellipsis');
    // The Show control and the mark never shrink.
    expect(rule(`\n${css}`, '.toggle')).toContain('flex: none');
    expect(rule(`\n${css}`, '.mark')).toContain('flex: none');
  });

  it('the chip is within the host: it never grows past the space the page has', () => {
    expect(rule(`\n${css}`, '.chip')).toContain('max-width: 100%');
  });
});

describe('the chip\'s words are never empty', () => {
  it('a label with no words is the plain name of what it stands for', () => {
    expect(chipWords('results', '')).toBe('Galamay results');
    expect(chipWords('instructions', '   ')).toBe('Galamay instructions');
    expect(chipWords('request', '')).toBe('Galamay request');
    expect(chipWords('results', 'Galamay: 1 result, List a folder: done')).toBe('Galamay: 1 result, List a folder: done');
    expect([RESULTS_LABEL, INSTRUCTIONS_LABEL, REQUEST_LABEL]).toEqual(['Galamay results', 'Galamay instructions', 'Galamay request']);
  });

  it('the labels the fold builds are never empty', () => {
    expect(resultsLabel(null)).not.toBe('');
    expect(resultsLabel('')).not.toBe('');
    expect(requestLabel([])).not.toBe('');
    expect(requestLabel(['fs.list'])).not.toBe('');
  });
});
