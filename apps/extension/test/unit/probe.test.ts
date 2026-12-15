// @vitest-environment jsdom
/**
 * The site probe: the verdict rule, the capped counts, an answer that never
 * holds page text, a probe that changes nothing on the page, and the answer
 * for a page that cannot be reached.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { ProbeRouter } from '../../src/background/probes.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import { capCount, answerFrom, orderedChecks, probeOk, unreachableAnswer, PROBE_MESSAGES_MIN_CHARS, PROBE_TIMEOUT_MS, UNKNOWN_PROVIDER } from '../../src/shared/probe.ts';
import { PROBE_CHECK_NAMES, PROBE_COMPOSER_CHARS_MAX, PROBE_FOUND_MAX, PROVIDER_ID_PATTERN, type ProbeCheck, type ProbeCheckName } from '../../src/shared/protocol.ts';
import { parseBgToContent, parseContentMessage, parsePanelMessage } from '../../src/shared/internal.ts';
import { parseEngineMessage, validateExtensionMessage } from '../../src/shared/validate.ts';

const checks = (c: Partial<Record<ProbeCheckName, number>>): ProbeCheck[] =>
  PROBE_CHECK_NAMES.map((name) => ({ name, found: c[name] ?? 0 }));

describe('probeOk: the verdict', () => {
  const good = { composer: 1, send_button: 1, stop_button: 0, user_message: 2, assistant_message: 2, chat_id: 1 };

  it('is true for a page with every part', () => {
    expect(probeOk({ checks: checks(good), composerChars: 12, hasMessages: true, unconfirmedSend: false })).toBe(true);
  });

  it('needs the message box exactly once', () => {
    expect(probeOk({ checks: checks({ ...good, composer: 0 }), composerChars: 0, hasMessages: true, unconfirmedSend: false })).toBe(false);
    expect(probeOk({ checks: checks({ ...good, composer: 2 }), composerChars: 0, hasMessages: true, unconfirmedSend: false })).toBe(false);
  });

  it('needs the send or the stop button, unless the box is empty', () => {
    const noButtons = { ...good, send_button: 0, stop_button: 0 };
    expect(probeOk({ checks: checks(noButtons), composerChars: 5, hasMessages: true, unconfirmedSend: false })).toBe(false);
    expect(probeOk({ checks: checks(noButtons), composerChars: 0, hasMessages: true, unconfirmedSend: false })).toBe(true);
    expect(probeOk({ checks: checks({ ...noButtons, stop_button: 1 }), composerChars: 5, hasMessages: true, unconfirmedSend: false })).toBe(true);
    expect(probeOk({ checks: checks({ ...noButtons, send_button: 3 }), composerChars: 5, hasMessages: true, unconfirmedSend: false })).toBe(true);
  });

  it('needs a user or an assistant message once the page shows any messages', () => {
    const none = { ...good, user_message: 0, assistant_message: 0 };
    expect(probeOk({ checks: checks(none), composerChars: 0, hasMessages: true, unconfirmedSend: false })).toBe(false);
    expect(probeOk({ checks: checks(none), composerChars: 0, hasMessages: false, unconfirmedSend: false })).toBe(true);
    expect(probeOk({ checks: checks({ ...none, user_message: 1 }), composerChars: 0, hasMessages: true, unconfirmedSend: false })).toBe(true);
    expect(probeOk({ checks: checks({ ...none, assistant_message: 1 }), composerChars: 0, hasMessages: true, unconfirmedSend: false })).toBe(true);
  });

  it('does not need the chat id: a new chat has none', () => {
    expect(probeOk({ checks: checks({ ...good, chat_id: 0 }), composerChars: 3, hasMessages: true, unconfirmedSend: false })).toBe(true);
  });

  it('is false for no checks at all', () => {
    expect(probeOk({ checks: [], composerChars: 0, hasMessages: false, unconfirmedSend: false })).toBe(false);
  });
});

describe('the counts', () => {
  it('are whole numbers within their cap', () => {
    expect(capCount(5, 999)).toBe(5);
    expect(capCount(5000, 999)).toBe(999);
    expect(capCount(-3, 999)).toBe(0);
    expect(capCount(2.9, 999)).toBe(2);
    expect(capCount(Number.NaN, 999)).toBe(0);
    expect(capCount(Number.POSITIVE_INFINITY, 999)).toBe(0);
  });

  it('the checks come in the fixed order, each capped', () => {
    const c = orderedChecks({ chat_id: 1, assistant_message: 4000, user_message: 2, stop_button: 0, send_button: 1, composer: 1 });
    expect(c.map((x) => x.name)).toEqual(['composer', 'send_button', 'stop_button', 'user_message', 'assistant_message', 'chat_id']);
    expect(c.map((x) => x.found)).toEqual([1, 1, 0, 2, PROBE_FOUND_MAX, 1]);
  });

  it('the answer caps the message box text count at 100,000', () => {
    const a = answerFrom({ checks: checks({ composer: 1, send_button: 1 }), busy: false, composerChars: 250_000, hasMessages: false, unconfirmedSend: false, looseMatch: false, hidden: false, mode: null });
    expect(a.composerChars).toBe(PROBE_COMPOSER_CHARS_MAX);
    expect(a.ok).toBe(true);
  });
});

// ---- a page ---------------------------------------------------------------

const MARKER = 'ZEBRA-MARKER-7731';

function buildPage(): void {
  document.body.replaceChildren();
  const list = document.createElement('main');
  list.id = 'messages';
  const composer = document.createElement('textarea');
  composer.id = 'composer';
  const send = document.createElement('button');
  send.id = 'send';
  const stop = document.createElement('button');
  stop.id = 'stop';
  stop.hidden = true;
  document.body.append(list, composer, send, stop);
  history.replaceState(null, '', '/c/chat1');
}

function message(role: 'user' | 'assistant', text: string): void {
  const m = document.createElement('div');
  m.dataset['role'] = role;
  m.dataset['messageId'] = `m${document.querySelectorAll('[data-role]').length}`;
  m.textContent = text;
  document.querySelector('#messages')?.append(m);
}

const composerEl = (): HTMLTextAreaElement => document.querySelector('#composer') as HTMLTextAreaElement;

beforeEach(buildPage);
afterEach(() => document.body.replaceChildren());

describe('ChatAdapter.probe', () => {
  it('a normal page: every part found, the box empty, nothing written', () => {
    message('user', 'hello');
    message('assistant', 'hi');
    const r = new ChatAdapter(mockProvider, window).probe();
    expect(r.checks).toEqual([
      { name: 'composer', found: 1 },
      { name: 'send_button', found: 1 },
      { name: 'stop_button', found: 0 },
      { name: 'user_message', found: 1 },
      { name: 'assistant_message', found: 1 },
      { name: 'chat_id', found: 1 },
    ]);
    expect(r.busy).toBe(false);
    expect(r.composerChars).toBe(0);
    expect(answerFrom(r).ok).toBe(true);
  });

  it('an empty new chat is fine: no messages, no chat id', () => {
    history.replaceState(null, '', '/');
    const a = answerFrom(new ChatAdapter(mockProvider, window).probe());
    expect(a.ok).toBe(true);
    expect(a.checks.find((c) => c.name === 'chat_id')?.found).toBe(0);
  });

  it('counts the stop button and says busy while the AI writes', () => {
    document.querySelector<HTMLElement>('#stop')?.removeAttribute('hidden');
    const r = new ChatAdapter(mockProvider, window).probe();
    expect(r.busy).toBe(true);
    expect(r.checks.find((c) => c.name === 'stop_button')?.found).toBe(1);
  });

  it('counts the characters in the box, never the text', () => {
    composerEl().value = `${MARKER} and some more words`;
    const r = new ChatAdapter(mockProvider, window).probe();
    expect(r.composerChars).toBe(`${MARKER} and some more words`.length);
  });

  it('caps what it found at 999, and the box text count at 100,000', () => {
    for (let i = 0; i < 1100; i++) message('user', 'x');
    composerEl().value = 'y'.repeat(150_000);
    const a = answerFrom(new ChatAdapter(mockProvider, window).probe());
    expect(a.checks.find((c) => c.name === 'user_message')?.found).toBe(999);
    expect(a.composerChars).toBe(100_000);
  });

  it('a send button that is gone while text waits in the box: not ok, send_button 0', () => {
    message('user', 'hello');
    document.querySelector('#send')?.remove();
    composerEl().value = 'a message I am writing';
    const a = answerFrom(new ChatAdapter(mockProvider, window).probe());
    expect(a.ok).toBe(false);
    expect(a.checks.find((c) => c.name === 'send_button')?.found).toBe(0);
  });

  it('a box that is empty needs no send button (many sites show it only with text)', () => {
    document.querySelector('#send')?.remove();
    expect(answerFrom(new ChatAdapter(mockProvider, window).probe()).ok).toBe(true);
  });

  it('messages shown that the adapter does not recognise: not ok', () => {
    const odd = document.createElement('div');
    odd.className = 'new-design-turn';
    odd.textContent = 'a turn in a layout the adapter has never seen '.repeat(20);
    document.querySelector('#messages')?.append(odd);
    const a = answerFrom(new ChatAdapter(mockProvider, window).probe());
    expect(a.ok).toBe(false);
    expect(a.checks.filter((c) => c.name === 'user_message' || c.name === 'assistant_message').map((c) => c.found)).toEqual([0, 0]);
  });

  it('a short greeting in the list and no messages (an empty chat): ok', () => {
    const greeting = document.createElement('div');
    greeting.textContent = 'Hello. How can I help you today?';
    document.querySelector('#messages')?.append(greeting);
    const r = new ChatAdapter(mockProvider, window).probe();
    expect(r.hasMessages).toBe(false);
    expect(answerFrom(r).ok).toBe(true);
  });

  it('text over 600 characters in the list and no user or assistant message found: not ok', () => {
    const odd = document.createElement('div');
    odd.textContent = 'x'.repeat(PROBE_MESSAGES_MIN_CHARS + 1);
    document.querySelector('#messages')?.append(odd);
    const r = new ChatAdapter(mockProvider, window).probe();
    expect(r.hasMessages).toBe(true);
    expect(answerFrom(r).ok).toBe(false);
  });

  it('counts the text with white space runs as one space, trimmed', () => {
    const many = document.createElement('div');
    // 700 characters, but only 300 once each run of white space is one space.
    many.textContent = `   ${'ab \n\n\t  '.repeat(100)}`;
    expect(many.textContent.length).toBeGreaterThan(PROBE_MESSAGES_MIN_CHARS);
    document.querySelector('#messages')?.append(many);
    expect(new ChatAdapter(mockProvider, window).probe().hasMessages).toBe(false);
    const edge = document.createElement('div');
    edge.textContent = ` ${'y'.repeat(PROBE_MESSAGES_MIN_CHARS)} `;
    document.querySelector('#messages')?.replaceChildren(edge);
    expect(new ChatAdapter(mockProvider, window).probe().hasMessages).toBe(false);
    edge.textContent = 'y'.repeat(PROBE_MESSAGES_MIN_CHARS + 1);
    expect(new ChatAdapter(mockProvider, window).probe().hasMessages).toBe(true);
  });

  it('a message box found twice: not ok', () => {
    const second = document.createElement('textarea');
    second.id = 'composer';
    document.body.append(second);
    const a = answerFrom(new ChatAdapter(mockProvider, window).probe());
    expect(a.ok).toBe(false);
    expect(a.checks[0]).toEqual({ name: 'composer', found: 2 });
  });

  it('the answer holds no page text: not the box, not a message', () => {
    message('user', `${MARKER} user`);
    message('assistant', `${MARKER} assistant`);
    composerEl().value = `${MARKER} draft`;
    const reading = new ChatAdapter(mockProvider, window).probe();
    const a = answerFrom(reading);
    // As the content script carries it to the background, and as the background sends it to the app.
    const internal = { k: 'probe_result', rid: 'r1', ok: a.ok, checks: a.checks, busy: a.busy, composerChars: a.composerChars };
    const wire = { v: 3, id: 'x1', type: 'probe_result', re: 'e1', tab: 4, provider: 'mock', ok: a.ok, checks: a.checks, busy: a.busy, composer_chars: a.composerChars };
    for (const text of [JSON.stringify(a), JSON.stringify(reading), JSON.stringify(internal), JSON.stringify(wire)]) expect(text).not.toContain(MARKER);
    expect(a.composerChars).toBe(`${MARKER} draft`.length);
  });

  it('changes nothing on the page: no mutation, no focus, no scroll', async () => {
    message('user', 'hello');
    const other = document.createElement('input');
    document.body.append(other);
    other.focus();
    const records: MutationRecord[] = [];
    const watch = new MutationObserver((r) => records.push(...r));
    watch.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
    const scroll = vi.fn();
    const focus = vi.fn();
    window.addEventListener('scroll', scroll, true);
    document.addEventListener('focusin', focus, true);
    // jsdom has no scrollIntoView: a probe must not call it, so it is given one to count.
    const scrollInto = vi.fn();
    (Element.prototype as unknown as { scrollIntoView: () => void }).scrollIntoView = scrollInto;
    const focusCall = vi.spyOn(HTMLElement.prototype, 'focus');
    new ChatAdapter(mockProvider, window).probe();
    await new Promise((r) => setTimeout(r, 0));
    records.push(...watch.takeRecords());
    watch.disconnect();
    expect(records).toEqual([]);
    expect(document.activeElement).toBe(other);
    expect(focus).not.toHaveBeenCalled();
    expect(scroll).not.toHaveBeenCalled();
    expect(scrollInto).not.toHaveBeenCalled();
    expect(focusCall).not.toHaveBeenCalled();
    focusCall.mockRestore();
    delete (Element.prototype as unknown as { scrollIntoView?: () => void }).scrollIntoView;
  });

  it('works while Galamay is switched off for the page', () => {
    const adapter = new ChatAdapter(mockProvider, window);
    adapter.start();
    adapter.setActive(false);
    expect(answerFrom(adapter.probe()).ok).toBe(true);
    adapter.dispose();
  });
});

describe('the answer for a page that cannot be reached', () => {
  it('is not ok, with no checks, not busy, no characters', () => {
    expect(unreachableAnswer()).toEqual({ ok: false, checks: [], busy: false, composerChars: 0 });
  });

  it('is a valid probe_result for a tab the extension does not know, by the provider "unknown"', () => {
    expect(PROVIDER_ID_PATTERN.test(UNKNOWN_PROVIDER)).toBe(true);
    const a = unreachableAnswer();
    const r = validateExtensionMessage({ v: 3, id: 'x1', type: 'probe_result', re: 'e9', tab: 99, provider: UNKNOWN_PROVIDER, ok: a.ok, checks: a.checks, busy: a.busy, composer_chars: a.composerChars });
    expect(r.ok).toBe(true);
  });
});

describe('ProbeRouter', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  const answer = { ok: true, checks: checks({ composer: 1, send_button: 1 }), busy: false, composerChars: 0 };

  it('hands the page its request and passes its answer on, once', () => {
    const sent: Array<[number, string]> = [];
    const router = new ProbeRouter((tab, rid) => (sent.push([tab, rid]), true), () => 'r1');
    const got: unknown[] = [];
    router.ask(7, (a) => got.push(a));
    expect(sent).toEqual([[7, 'r1']]);
    expect(router.answered(7, 'r1', answer)).toBe(true);
    expect(router.answered(7, 'r1', answer)).toBe(false);
    expect(got).toEqual([answer]);
    // The timer is gone: no second answer follows.
    vi.advanceTimersByTime(PROBE_TIMEOUT_MS * 2);
    expect(got).toHaveLength(1);
    expect(router.pending).toBe(0);
  });

  it('no answer within 3 seconds: the unreachable answer, once', () => {
    const router = new ProbeRouter(() => true, () => 'r1');
    const got: unknown[] = [];
    router.ask(7, (a) => got.push(a));
    vi.advanceTimersByTime(PROBE_TIMEOUT_MS - 1);
    expect(got).toEqual([]);
    vi.advanceTimersByTime(1);
    expect(got).toEqual([unreachableAnswer()]);
    // A late answer is not taken.
    expect(router.answered(7, 'r1', answer)).toBe(false);
    expect(got).toHaveLength(1);
  });

  it('a tab with no content script is answered at once', () => {
    const router = new ProbeRouter(() => false, () => 'r1');
    const got: unknown[] = [];
    router.ask(7, (a) => got.push(a));
    expect(got).toEqual([unreachableAnswer()]);
    expect(router.pending).toBe(0);
    vi.advanceTimersByTime(PROBE_TIMEOUT_MS * 2);
    expect(got).toHaveLength(1);
  });

  it('an answer from another tab does not settle the request', () => {
    const router = new ProbeRouter(() => true, () => 'r1');
    const got: unknown[] = [];
    router.ask(7, (a) => got.push(a));
    expect(router.answered(8, 'r1', answer)).toBe(false);
    expect(got).toEqual([]);
    vi.advanceTimersByTime(PROBE_TIMEOUT_MS);
    expect(got).toEqual([unreachableAnswer()]);
  });
});

describe('the messages', () => {
  const result = { v: 3, id: 'x1', type: 'probe_result', re: 'e1', tab: 4, provider: 'mock', ok: true, checks: checks({ composer: 1 }), busy: false, composer_chars: 0 };

  it('the engine message probe needs a tab', () => {
    expect(parseEngineMessage(JSON.stringify({ v: 3, id: 'e1', type: 'probe', tab: 4 }))).toEqual({ ok: true, value: { v: 3, id: 'e1', type: 'probe', tab: 4 } });
    expect(parseEngineMessage(JSON.stringify({ v: 3, id: 'e1', type: 'probe' })).ok).toBe(false);
  });

  it('probe_result is valid with its limits kept', () => {
    expect(validateExtensionMessage(result).ok).toBe(true);
    expect(validateExtensionMessage({ ...result, checks: [] }).ok).toBe(true);
    expect(validateExtensionMessage({ ...result, checks: checks({ user_message: 999 }), composer_chars: 100_000 }).ok).toBe(true);
  });

  it('probe_result breaks no limit', () => {
    expect(validateExtensionMessage({ ...result, re: undefined }).ok).toBe(false);
    expect(validateExtensionMessage({ ...result, provider: 'Not Valid' }).ok).toBe(false);
    expect(validateExtensionMessage({ ...result, checks: [{ name: 'composer', found: 1000 }] }).ok).toBe(false);
    expect(validateExtensionMessage({ ...result, checks: [{ name: 'sidebar', found: 1 }] }).ok).toBe(false);
    expect(validateExtensionMessage({ ...result, checks: Array.from({ length: 12 }, () => ({ name: 'composer', found: 1 })) }).ok).toBe(true);
    expect(validateExtensionMessage({ ...result, checks: Array.from({ length: 13 }, () => ({ name: 'composer', found: 1 })) }).ok).toBe(false);
    expect(validateExtensionMessage({ ...result, composer_chars: 100_001 }).ok).toBe(false);
    expect(validateExtensionMessage({ ...result, ok: 'yes' }).ok).toBe(false);
  });

  it('the parts of the extension read them with the same limits', () => {
    expect(parseBgToContent({ k: 'probe', rid: 'r1' })).toEqual({ k: 'probe', rid: 'r1' });
    expect(parseBgToContent({ k: 'probe' })).toBeNull();
    expect(parsePanelMessage({ k: 'probe', tab: 4 })).toEqual({ k: 'probe', tab: 4 });
    expect(parsePanelMessage({ k: 'probe', tab: -1 })).toBeNull();
    const own = { k: 'probe_result', rid: null, ok: false, checks: checks({ composer: 1 }), busy: false, composerChars: 3 };
    expect(parseContentMessage(own)).toEqual(own);
    expect(parseContentMessage({ ...own, rid: 'r1' })).toMatchObject({ rid: 'r1' });
    expect(parseContentMessage({ ...own, checks: [{ name: 'composer', found: 1000 }] })).toBeNull();
    expect(parseContentMessage({ ...own, checks: [{ name: 'composer', found: 1 }, { name: 'composer', found: 1 }] })).toBeNull();
    expect(parseContentMessage({ ...own, composerChars: 100_001 })).toBeNull();
    expect(parseContentMessage({ ...own, text: MARKER })).toEqual(own);
  });
});
