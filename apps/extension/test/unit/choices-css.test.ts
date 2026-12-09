import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

/** docs/design.md, "Check boxes and choices": a check box is a square; a choice of one (a radio) is round. */
const css = readFileSync(new URL('../../src/ui/app.css', import.meta.url), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
const rule = (selector: string): string => {
  // The rule whose whole selector is `selector`: only white space between it and the end of the rule before it.
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/\n/g, '\\s*');
  const m = new RegExp(`\\}\\s*(${escaped}) \\{`).exec(css);
  expect(m).not.toBeNull();
  const at = (m?.index ?? 0) + 1;
  return css.slice(at, css.indexOf('}', at));
};

describe('check boxes and choices', () => {
  it('a radio is a ring with a round dot', () => {
    expect(rule("input[type='radio']")).toContain('border-radius: 50%');
    expect(rule("input[type='radio']:checked::before")).toContain('border-radius: 50%');
  });

  it('a check box stays square', () => {
    expect(rule("input[type='checkbox']")).not.toContain('50%');
    expect(rule("input[type='checkbox'],\ninput[type='radio']")).toContain('border-radius: var(--gm-radius-sm)');
  });
});
