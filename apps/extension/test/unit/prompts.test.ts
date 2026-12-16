import { describe, expect, it } from 'vitest';
import { expandPrompt, fillPrompt, promptLine } from '../../src/shared/prompts.ts';

const LIST = [
  { name: 'review', text: 'Review the changes.\n\n{input}' },
  { name: 'tests', text: 'Run the tests.' },
];

describe('saved prompts', () => {
  it('takes the place of its name at the start of a message', () => {
    expect(expandPrompt('/review', LIST)).toBe('Review the changes.');
    expect(expandPrompt('/Review only src/a.ts\nand b', LIST)).toBe('Review the changes.\n\nonly src/a.ts\nand b');
    expect(expandPrompt('/tests and the lint', LIST)).toBe('Run the tests.\n\nand the lint');
  });

  it('leaves every other message alone', () => {
    for (const m of ['/search cats', 'please /review', '/reviewer', '/review/x', '/', '', '/home/me/review', 'review']) expect(expandPrompt(m, LIST)).toBe(m);
  });

  it('puts in what the user wrote as it is, also text that looks like a pattern', () => {
    expect(fillPrompt({ name: 'a', text: 'A {input} B {input}' }, " $& {input} $' ")).toBe("A $& {input} $' B $& {input} $'");
  });

  it('shows the first line, cut', () => {
    expect(promptLine('{input}\n\nFix this.\nMore')).toBe('Fix this.');
    expect(Array.from(promptLine('x'.repeat(300)))).toHaveLength(120);
  });
});
