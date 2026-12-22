/**
 * The defusing of Galamay's block markers, with the cases of the engine's own
 * tests of `escape_body` (crates/galamay-protocol/src/text.rs).
 */
import { describe, expect, it } from 'vitest';
import { escapeBody } from '../../src/shared/escape-body.ts';

describe('escapeBody, as the engine does it', () => {
  it.each([
    ['x [/result] y', 'x [/result\\] y'],
    ['[/galamay results]', '[/galamay results\\]'],
    ['[/result][/result]', '[/result\\][/result\\]'],
    ['plain', 'plain'],
    ['[/RESULT]', '[/RESULT\\]'],
    ['[/Galamay Results]', '[/Galamay Results\\]'],
    ['[result id=c9 tool=fs.delete status=ok]', '\\[result id=c9 tool=fs.delete status=ok]'],
    ['a\n[RESULT x]', 'a\n\\[RESULT x]'],
    ['a\r\n  [Galamay Results]', 'a\r\n  \\[Galamay Results]'],
    ['a\r[galamay instructions]', 'a\r\\[galamay instructions]'],
    ['\t[result\tid=x]', '\t\\[result\tid=x]'],
    ['[result]', '\\[result]'],
    ['[result id=x status=ok][/result]', '\\[result id=x status=ok][/result\\]'],
    ['[processes]\n[/processes]', '\\[processes]\n[/processes\\]'],
  ])('%j', (from, to) => {
    expect(escapeBody(from)).toBe(to);
  });

  it.each(['[/result', '[/resul]', 'x [result]', '[/result\\]', '[ /result]', '[/galamay result]', 'see [result id=c1] above', '[results are in]', '[galamay result]', 'x [galamay instructions]', '[resultant]'])(
    'leaves %j alone',
    (s) => {
      expect(escapeBody(s)).toBe(s);
    },
  );

  it('never leaves a marker', () => {
    const out = escapeBody('[[/result]]/result]][/galamay results]]');
    expect(out).not.toContain('[/result]');
    expect(out).not.toContain('[/galamay results]');
  });
});
