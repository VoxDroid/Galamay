import { describe, expect, it } from 'vitest';
import { parseBgToContent, parseContentMessage } from '../../src/shared/internal.ts';
import { validateEngineMessage } from '../../src/shared/validate.ts';

const say = (over: Record<string, unknown> = {}): unknown => ({ v: 3, type: 'say', id: 'e41', tab: 1742, text: 'Run the tests again.', ...over });

describe('the engine say message', () => {
  it('is read with its tab and text', () => {
    const r = validateEngineMessage(say());
    expect(r.ok && r.value).toMatchObject({ type: 'say', id: 'e41', tab: 1742, text: 'Run the tests again.' });
  });

  it('keeps the text as it is, also with the [galamay marker in it', () => {
    const r = validateEngineMessage(say({ text: '[galamay results]\nhello' }));
    expect(r.ok && (r.value as { text: string }).text).toBe('[galamay results]\nhello');
  });

  it.each([
    ['no text', { text: undefined }],
    ['empty text', { text: '' }],
    ['text as a number', { text: 5 }],
    ['text of 8,001 characters', { text: 'x'.repeat(8001) }],
    ['no tab', { tab: undefined }],
    ['a tab as text', { tab: '1742' }],
  ])('refuses %s', (_n, over) => {
    expect(validateEngineMessage(say(over)).ok).toBe(false);
  });

  it('takes 8,000 characters', () => {
    expect(validateEngineMessage(say({ text: 'x'.repeat(8000) })).ok).toBe(true);
  });
});

describe('the say messages inside the extension', () => {
  it('the answer of a page is read with or without an error', () => {
    expect(parseContentMessage({ k: 'say_result', rid: 'r1', ok: true })).toEqual({ k: 'say_result', rid: 'r1', ok: true });
    expect(parseContentMessage({ k: 'say_result', rid: 'r1', ok: false, error: 'chat_busy' })).toEqual({ k: 'say_result', rid: 'r1', ok: false, error: 'chat_busy' });
  });

  it('refuses an answer without a request id or with a wrong type', () => {
    expect(parseContentMessage({ k: 'say_result', ok: true })).toBeNull();
    expect(parseContentMessage({ k: 'say_result', rid: 'r1', ok: 'yes' })).toBeNull();
    expect(parseContentMessage({ k: 'say_result', rid: 'r1', ok: false, error: 5 })).toBeNull();
  });

  it('the request to a page needs a request id and a text', () => {
    expect(parseBgToContent({ k: 'say', rid: 'r1', text: 'hi' })).toEqual({ k: 'say', rid: 'r1', text: 'hi' });
    expect(parseBgToContent({ k: 'say', rid: 'r1', text: '' })).toBeNull();
    expect(parseBgToContent({ k: 'say', text: 'hi' })).toBeNull();
  });
});
