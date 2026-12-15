// @vitest-environment jsdom
/**
 * OpenRouter, 2026-12-15: the site gives a new room its id (`room=orc-...`)
 * before any message. Such a room has no message list; its preset cards
 * stand in its place (`emptyChat`). That is no problem, and a reply restored
 * from before a reload is not waited for in it.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { openRouterProvider as spec } from '../../src/providers/openrouter.ts';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, flush, load, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  vi.useRealTimers();
});

const ROOM = 'orc-1765000000-AbCdEfGhIjKlMnOpQrSt';
const PRESETS = '[data-testid="playground-model-presets"]';
const texts = (a: ChatAdapter): string[] => a.traceList().map((e) => e.text);

describe('OpenRouter: an empty room that has its id', () => {
  it('the spec names the preset cards as the empty chat', () => {
    expect(spec.emptyChat).toBe(PRESETS);
  });

  it('with the preset cards and no message list, the page is ready: no problem, no error', async () => {
    load('openrouter', 'idle', `/chat?room=${ROOM}`);
    const states: string[] = [];
    const a = new ChatAdapter(spec, window, { onState: (s) => states.push(s) });
    a.start();
    expect(a.chatId()).toBe(ROOM);
    expect(document.querySelector(spec.messageList)).toBeNull();
    await vi.advanceTimersByTimeAsync(5000);
    expect(a.problems()).toEqual([]);
    expect(a.state()).toBe('ready');
    expect(states).not.toContain('error');
    expect(texts(a).some((x) => x.startsWith('problem '))).toBe(false);
    a.dispose();
  });

  it('without the preset cards the missing list is a problem again, after the hold', async () => {
    load('openrouter', 'idle', `/chat?room=${ROOM}`);
    const { a } = start(spec);
    expect(a.problems()).toEqual([]);
    $(PRESETS).remove();
    expect(a.problems()).toEqual([]);
    await vi.advanceTimersByTimeAsync(1600);
    expect(a.problems()).toEqual(['messages']);
    expect(a.state()).toBe('error');
  });

  it('hidden preset cards do not count', async () => {
    load('openrouter', 'idle', `/chat?room=${ROOM}`);
    const { a } = start(spec);
    $(PRESETS).hidden = true;
    await vi.advanceTimersByTimeAsync(1600);
    expect(a.problems()).toEqual(['messages']);
  });

  it('a message of Galamay waiting to be drawn: the preset cards no longer excuse the missing list', async () => {
    load('openrouter', 'idle', `/chat?room=${ROOM}`);
    const { a } = start(spec);
    // The send button stays off, so the text is typed and waits.
    const res = a.send('[galamay results]\nok');
    await flush();
    // The hold of a missing part counts from the first look at it.
    expect(a.problems()).toEqual([]);
    await vi.advanceTimersByTimeAsync(1800);
    expect(a.problems()).toEqual(['messages']);
    await vi.advanceTimersByTimeAsync(5000);
    await expect(res).resolves.toEqual({ ok: false, error: 'send_button_unavailable' });
  });

  it('a reply restored from before a reload is let go in an empty room, after the hold', async () => {
    load('openrouter', 'idle', `/chat?room=${ROOM}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    expect(a.state()).toBe('busy');
    await vi.advanceTimersByTimeAsync(1000);
    expect(a.state()).toBe('busy');
    await vi.advanceTimersByTimeAsync(700);
    expect(a.state()).toBe('ready');
    expect(texts(a)).toContain('reply_dropped turn=1 why=empty_chat');
    expect(texts(a)).toContain('expect cleared why=empty_chat');
    expect(done).toEqual([]);
  });

  it('a reply restored in a room that shows messages is still waited for', async () => {
    load('openrouter', 'streaming', `/chat?room=${ROOM}`);
    const { a } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await vi.advanceTimersByTimeAsync(3000);
    expect(a.state()).toBe('busy');
    expect(texts(a).some((x) => x.includes('empty_chat'))).toBe(false);
  });
});
