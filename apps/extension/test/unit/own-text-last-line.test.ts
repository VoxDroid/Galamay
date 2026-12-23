/** The end of a message as a site may draw it (`endsAlike` in src/shared/own-text.ts). */
import { describe, expect, it } from 'vitest';
import { endsAlike } from '../../src/shared/own-text.ts';

describe('whether the page shows the last line that was sent', () => {
  it('a long one anywhere, whatever the site adds around it', () => {
    expect(endsAlike('rules\nShow the largest files. Copy Edit', 'rules\n\n- Show the *largest* files.')).toBe(true);
    expect(endsAlike('rules\nWhat is the weather like', 'rules\n\nShow the largest files')).toBe(false);
  });

  it('a short one near the end, a very short one only at the end', () => {
    expect(endsAlike('rules\nfix it\nCopy', 'rules\nfix it')).toBe(true);
    expect(endsAlike('fix it, by all the rules that are written down here', 'rules\nfix it')).toBe(false);
    expect(endsAlike('rules\ngo', 'rules\ngo\n\n```')).toBe(true);
    expect(endsAlike('rules\ngo on', 'rules\ngo')).toBe(false);
  });

  it('list numbers do not count, but a line of digits is compared as it is', () => {
    expect(endsAlike('rules\nbuild', 'rules\n2. build')).toBe(true);
    expect(endsAlike('rules\n42', 'rules\n42')).toBe(true);
    expect(endsAlike('rules\n43', 'rules\n42')).toBe(false);
  });

  it('a link drawn as its words, a picture drawn as no text', () => {
    expect(endsAlike('rules\nRead the notes', 'rules\nRead [the notes](https://example.com/a_(b)/c "Notes")')).toBe(true);
    expect(endsAlike('rules\nRead the notes', 'rules\nRead the notes\n\n![a chart](chart.png)')).toBe(true);
    expect(endsAlike('rules\nRead the paper', 'rules\nRead [the notes](https://example.com)')).toBe(false);
    // Nothing but a picture says nothing about the end of the page.
    expect(endsAlike('rules', '![a chart](chart.png)')).toBe(false);
    const block = '[galamay instructions]\nrules\n[/galamay instructions]';
    expect(endsAlike(`${block}\nanother question`, `${block}\n\n![a chart](chart.png)`)).toBe(false);
  });

  it('a text without a word ends any page', () => {
    expect(endsAlike('rules', '...')).toBe(true);
  });
});
