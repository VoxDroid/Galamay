import { describe, expect, it } from 'vitest';
import { NOT_WAITING_WORDS, appErrorWords, taskErrorWords, type TaskRequest } from '../../src/shared/app-error-words.ts';
import { ERROR_CODES } from '../../src/shared/protocol.ts';

const WHATS: TaskRequest[] = ['decision', 'stop', 'undo'];
const CODES = [...ERROR_CODES, 'a_code_this_version_does_not_know'];

describe('what the user is told when the app answers with an error', () => {
  it('a late answer to a request is a plain note that the answer changed nothing (the app or its approval mode decided first)', () => {
    expect(taskErrorWords('decision', 'not_waiting')).toBe(NOT_WAITING_WORDS);
    expect(NOT_WAITING_WORDS).toBe('This was already answered, in the Galamay app or by its approval mode. Your answer changed nothing.');
  });

  it('never shows an error code or the app\'s own message, for any code and any request', () => {
    for (const what of WHATS) {
      for (const code of CODES) {
        const words = taskErrorWords(what, code);
        expect(words.length, `${what} ${code}`).toBeGreaterThan(0);
        expect(words, `${what} ${code}`).not.toMatch(/_|`/);
        for (const c of CODES.filter((x) => x.includes('_'))) expect(words).not.toContain(c);
      }
    }
    for (const code of CODES) {
      const words = appErrorWords(code, 'Call `m1` is not waiting for a decision in this task.');
      // Only `internal` carries the app's message, the one thing that says what went wrong.
      if (code !== 'internal') expect(words).not.toContain('m1');
      for (const c of CODES.filter((x) => x.includes('_'))) expect(words).not.toContain(c);
    }
  });

  it('a refused answer says nothing was approved or denied', () => {
    for (const code of CODES.filter((c) => c !== 'not_waiting')) expect(taskErrorWords('decision', code)).toMatch(/nothing was approved or denied/i);
  });
});
