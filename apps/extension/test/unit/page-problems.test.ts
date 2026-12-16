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
import { sendBlockedWords } from '../../src/shared/app-error-words.ts';
import { noticeAlertKind, pageProblemText } from '../../src/ui/lib/text.ts';

const SESSION = 'abcdefghijklmnopqrstuv';

describe('page problems in content messages', () => {
  it('passes named problems on, without repeats', () => {
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'error', problems: ['composer', 'messages', 'composer'] })).toEqual({
      k: 'state',
      chatId: null,
      session: SESSION,
      state: 'error',
      problems: ['composer', 'messages'],
      notes: [],
    });
  });

  it('passes named notes on; an unknown note, or more notes than there are, makes the message invalid', () => {
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'ready', notes: ['web_search', 'background', 'site_asks', 'web_search'] })).toBeNull();
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'needs_user', notes: ['site_asks'] })).toMatchObject({ notes: ['site_asks'] });
    // A note twice is told once.
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'ready', notes: ['background', 'background'] })).toMatchObject({ notes: ['background'] });
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'ready', notes: ['web_search'] })).toMatchObject({
      state: 'ready',
      problems: [],
      notes: ['web_search'],
    });
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'ready', notes: ['something'] })).toBeNull();
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'ready', notes: 'web_search' })).toBeNull();
  });

  it('absent problems are none (a page script of an older build)', () => {
    expect(parseContentMessage({ k: 'state', chatId: null, session: SESSION, state: 'ready' })).toEqual({
      k: 'state',
      chatId: null,
      session: SESSION,
      state: 'ready',
      problems: [],
      notes: [],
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

describe('a user message held back because the instructions could not go in', () => {
  it('passes on only the two known reasons', () => {
    expect(parseContentMessage({ k: 'send_blocked', reason: 'not_inserted' })).toEqual({ k: 'send_blocked', reason: 'not_inserted' });
    expect(parseContentMessage({ k: 'send_blocked', reason: 'pasted_as_attachment' })).toEqual({ k: 'send_blocked', reason: 'pasted_as_attachment' });
    for (const reason of [undefined, '', 'not_sent', 'C:/Users/me/a.txt', 1, ['not_inserted']]) {
      expect(parseContentMessage({ k: 'send_blocked', reason })).toBeNull();
    }
  });

  it('tells the user in plain words that nothing was sent, why, and what to do', () => {
    const plain = sendBlockedWords('not_inserted');
    expect(plain).toBe(
      "Your message was not sent: Galamay's instructions could not be added to it as text on this site. Your text is back in the message box. Send it again. If this keeps happening, the site may have changed.",
    );
    const file = sendBlockedWords('pasted_as_attachment');
    expect(file).toContain("turned Galamay's instructions into an attached file");
    expect(file).toContain('Send it again. If this keeps happening, the site may have changed.');
    for (const w of [plain, file]) expect(w).not.toMatch(/not_inserted|pasted_as_attachment/);
    expect(noticeAlertKind('not_sent')).toBe('not_done');
  });
});
