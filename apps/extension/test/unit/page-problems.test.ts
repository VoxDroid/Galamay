/**
 * The page health signal (what keeps Galamay from working on a page, by
 * name) on its way from the content script to the side panel, and a guard
 * that the content script never writes HTML into a page: some chat sites
 * enforce Trusted Types, and an HTML sink would throw there.
 */
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { parseContentMessage } from '../../src/shared/internal.ts';
import { pageProblemText } from '../../src/ui/lib/text.ts';

const SESSION = 'abcdefghijklmnopqrstuv';

describe('page problems in content messages', () => {
  it('passes named problems on, without repeats', () => {
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'error', problems: ['composer', 'messages', 'composer'] })).toEqual({
      k: 'state',
      chatId: null,
      session: SESSION,
      state: 'error',
      problems: ['composer', 'messages'],
    });
  });

  it('absent problems are none (a page script of an older build)', () => {
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'ready' })).toEqual({
      k: 'state',
      chatId: null,
      session: SESSION,
      state: 'ready',
      problems: [],
    });
  });

  it.each([[['nonsense']], [['composer', 'x']], ['composer'], [[1]], [['off_route', 'design', 'composer', 'messages', 'composer']]])(
    'refuses a message with problems %j',
    (problems) => {
      expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'error', problems })).toBeNull();
      expect(parseContentMessage({ k: 'hello', chatId: null, session: SESSION, state: 'error', inflight: [], lost: 0, problems })).toBeNull();
    },
  );
});

describe('page problem words', () => {
  it('names what is missing, and says nothing when nothing is', () => {
    expect(pageProblemText([])).toBeNull();
    expect(pageProblemText(['composer'])).toBe(
      'Galamay cannot find the message box on this page. The site may have changed; Galamay does nothing here until it is updated.',
    );
    expect(pageProblemText(['composer', 'messages'])).toContain('the message box or the list of messages');
    expect(pageProblemText(['off_route'])).toBe('Not a chat page of this site. Open a chat to use Galamay here.');
    expect(pageProblemText(['design'])).toBe('This version of the chat page is not supported yet, so Galamay does nothing on it.');
  });
});

describe('the content script writes no HTML into pages', () => {
  const dir = join(import.meta.dirname, '../../src/content');
  const files = readdirSync(dir).filter((f) => f.endsWith('.ts'));

  it.each(files)('%s uses no HTML sink', (file) => {
    const src = readFileSync(join(dir, file), 'utf8');
    for (const sink of ['innerHTML', 'outerHTML', 'insertAdjacentHTML', 'createContextualFragment', 'DOMParser', 'document.write', 'srcdoc', 'setHTML']) {
      expect(src.includes(sink), `${file} contains ${sink}`).toBe(false);
    }
  });
});
