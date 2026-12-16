// @vitest-environment jsdom
/**
 * A send the page showed but Galamay could not confirm makes the site check
 * fail: the last send ended as not sent while a new user message appeared
 * that matched nothing (what a changed site looks like). The flag stays in
 * the page (`ChatAdapter.probe`), and `probeOk` turns it into a failed check.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import { answerFrom, probeOk } from '../../src/shared/probe.ts';
import { PROBE_CHECK_NAMES, type ProbeCheck } from '../../src/shared/protocol.ts';

const checks: ProbeCheck[] = PROBE_CHECK_NAMES.map((name) => ({ name, found: name === 'composer' || name === 'send_button' ? 1 : 0 }));

describe('probeOk with an unconfirmed send', () => {
  it('is false when the last send was left unconfirmed, whatever else is right', () => {
    expect(probeOk({ checks, composerChars: 0, hasMessages: false, unconfirmedSend: false })).toBe(true);
    expect(probeOk({ checks, composerChars: 0, hasMessages: false, unconfirmedSend: true })).toBe(false);
  });
});

/** How the page draws a sent message; the page may draw it so the adapter cannot match it. */
let render: (text: string) => string;
let adapter: ChatAdapter | null = null;
let n = 0;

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
  send.addEventListener('click', () => {
    if (composer.value.trim() === '') return;
    const shown = render(composer.value);
    composer.value = '';
    if (shown === '') return; // the page took the click and drew nothing
    const m = document.createElement('div');
    m.dataset['role'] = 'user';
    m.dataset['messageId'] = `u${n++}`;
    m.textContent = shown;
    list.append(m);
  });
}

const composer = (): HTMLTextAreaElement => document.querySelector('#composer') as HTMLTextAreaElement;

beforeEach(() => {
  vi.useFakeTimers();
  buildPage();
  render = (t) => t;
  adapter = new ChatAdapter(mockProvider, window);
  adapter.start();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
});

const flag = (): boolean => (adapter as ChatAdapter).probe().unconfirmedSend;
const verdict = (): boolean => answerFrom((adapter as ChatAdapter).probe()).ok;

/** Runs `send` or `say` until it answers. */
async function finish<T>(p: Promise<T>): Promise<T> {
  await vi.advanceTimersByTimeAsync(15_000);
  return p;
}

describe.each([
  ['send', (a: ChatAdapter, text: string) => a.send(text, 'k1')],
  ['say', (a: ChatAdapter, text: string) => a.say(text)],
] as const)('%s', (_name, go) => {
  it('is fine before anything was sent', () => {
    expect(flag()).toBe(false);
    expect(verdict()).toBe(true);
  });

  it('a send seen sent: no flag, the check passes', async () => {
    const r = await finish(go(adapter as ChatAdapter, 'hello there'));
    expect(r).toEqual({ ok: true });
    expect(flag()).toBe(false);
    expect(verdict()).toBe(true);
  });

  it('not sent and no new message on the page: no flag (a page that did nothing is not a changed site)', async () => {
    render = () => '';
    const r = await finish(go(adapter as ChatAdapter, 'hello there'));
    expect(r).toEqual({ ok: false, error: 'not_sent' });
    expect(flag()).toBe(false);
    expect(verdict()).toBe(true);
  });

  it('not sent although a new user message appeared that matched nothing: flagged, and the check fails', async () => {
    render = (t) => `Sent: ${t.toUpperCase()}`;
    const r = await finish(go(adapter as ChatAdapter, 'hello there'));
    expect(r).toEqual({ ok: false, error: 'not_sent' });
    expect(flag()).toBe(true);
    expect(verdict()).toBe(false);
  });

  it('a later send that is confirmed clears the flag', async () => {
    render = (t) => `Sent: ${t.toUpperCase()}`;
    await finish(go(adapter as ChatAdapter, 'hello there'));
    expect(flag()).toBe(true);
    // The box still holds the first text; the user clears it, and the page reads right again.
    composer().value = '';
    render = (t) => t;
    const r = await finish(go(adapter as ChatAdapter, 'second words'));
    expect(r).toEqual({ ok: true });
    expect(flag()).toBe(false);
    expect(verdict()).toBe(true);
  });

  it('a send that failed before anything was typed leaves the flag as it was', async () => {
    render = (t) => `Sent: ${t.toUpperCase()}`;
    await finish(go(adapter as ChatAdapter, 'hello there'));
    expect(flag()).toBe(true);
    // The box holds a draft: refused at once, nothing typed, nothing learned.
    composer().value = 'a draft';
    const r = await go(adapter as ChatAdapter, 'again');
    expect(r.ok).toBe(false);
    expect(flag()).toBe(true);
  });
});
