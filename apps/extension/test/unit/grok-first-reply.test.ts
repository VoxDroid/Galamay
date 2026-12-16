// @vitest-environment jsdom
/**
 * The first reply in a brand-new Grok chat, sent with `say` and the
 * instruction block in front, in every order the page may give the address
 * its chat id (before the reply, while it streams, after its last text,
 * after its done marker, or with `?rid=` changing at the end), also when the
 * page draws the messages again at that moment. Exactly one `assistant_done`
 * with the request must reach the app each time.
 *
 * The page is a hand-written Grok-shaped fake that uses the real Grok spec
 * (test/unit/grok-page.ts, which also holds the background half).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { UUID } from './provider-fixtures.ts';
import { BLOCK, GrokPage, PROMPT, REQUEST, RID_A, RID_B, Tab } from './grok-page.ts';

// ---- the scenarios -----------------------------------------------------------

let tab: Tab | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  tab?.adapter.dispose();
  tab = null;
  Reflect.deleteProperty(document, 'execCommand');
  vi.useRealTimers();
});

const tick = async (ms: number): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
};

/** The page, the adapter, and `say` sent; resolves once the user's row is on the page. */
async function begin(before?: (p: GrokPage) => void): Promise<{ page: GrokPage; tab: Tab; said: Promise<{ ok: true } | { ok: false; error: string }> }> {
  const page = new GrokPage();
  before?.(page);
  tab = new Tab();
  tab.adapter.holdInstructions(BLOCK);
  const said = tab.adapter.say(PROMPT);
  await tick(50);
  return { page, tab, said };
}

/** The reply as the fast model writes it: starts, grows, then stops with the footer. */
interface Steps {
  /** Runs before the message is sent. */
  before?: (p: GrokPage) => void;
  /** Runs between the user's row and the start of the reply. */
  beforeReply?: (p: GrokPage) => void | Promise<void>;
  /** After the reply started, before its text is complete. */
  whileStreaming?: (p: GrokPage) => void | Promise<void>;
  /** After the last text, before the footer. */
  beforeDone?: (p: GrokPage) => void | Promise<void>;
  /** After the footer (the reply is done on the page). */
  afterDone?: (p: GrokPage) => void | Promise<void>;
}

async function play(steps: Steps): Promise<Tab> {
  const { page, tab: t, said } = await begin(steps.before);
  await steps.beforeReply?.(page);
  await tick(300);
  page.startReply();
  await tick(200);
  page.stream('');
  await steps.whileStreaming?.(page);
  await tick(200);
  page.stream(REQUEST.slice('```galamay\n'.length, -4));
  await tick(300);
  await steps.beforeDone?.(page);
  await tick(100);
  page.finish();
  await tick(100);
  await steps.afterDone?.(page);
  // Longer than the quiet time (1 s) and the longest wait of a late id (5 s).
  await tick(8000);
  await expect(said).resolves.toEqual({ ok: true });
  return t;
}

/** Exactly one reply with the request, to the chat the app was told of last. */
function expectOneReply(t: Tab): void {
  expect(t.out.filter((o) => o.type === 'user_message')).toHaveLength(1);
  const done = t.out.filter((o) => o.type === 'assistant_done');
  expect(done.map((d) => d.text)).toEqual([REQUEST]);
  expect(t.replies.map((d) => d.text)).toEqual([REQUEST]);
  expect(t.log).toEqual([]);
}

describe('the first reply in a new Grok chat, sent with say and the instruction block in front', () => {
  it('the instruction block goes in front and the page shows the user row (the setup works)', async () => {
    const { tab: t, said } = await begin();
    await tick(500);
    await expect(said).resolves.toEqual({ ok: true });
    const row = document.querySelector('[data-bubble-text]')?.textContent ?? '';
    expect(row.startsWith(BLOCK)).toBe(true);
    expect(row.endsWith(PROMPT)).toBe(true);
    expect(t.sent.filter((m) => m.k === 'user_message').map((m) => m.text)).toEqual([PROMPT]);
  });

  it('a. the id comes before the reply starts', async () => {
    const t = await play({ beforeReply: (p) => p.route(`/c/${UUID}`) });
    expectOneReply(t);
  });

  it('a0. the id comes before the user row is drawn at all', async () => {
    const t = await play({
      before: (p) => {
        p.deferUser = true;
      },
      beforeReply: (p) => {
        p.route(`/c/${UUID}`);
        p.showUser();
      },
    });
    expectOneReply(t);
  });

  it('a2. the id comes at the same moment as the user row, before the reply, and with ?rid', async () => {
    const t = await play({ beforeReply: (p) => p.route(`/c/${UUID}?rid=${RID_A}`) });
    expectOneReply(t);
  });

  it('b. the id comes while the reply streams', async () => {
    const t = await play({ whileStreaming: (p) => p.route(`/c/${UUID}`) });
    expectOneReply(t);
  });

  it('c. the id comes after the last text, before the done marker', async () => {
    const t = await play({ beforeDone: (p) => p.route(`/c/${UUID}`) });
    expectOneReply(t);
  });

  it.each([200, 1000, 5000])('d. the id comes %i ms after the reply is fully done', async (ms) => {
    const t = await play({
      afterDone: async (p) => {
        await tick(ms);
        p.route(`/c/${UUID}`);
      },
    });
    expectOneReply(t);
  });

  it('e. the id comes first and ?rid= changes when the reply ends', async () => {
    const t = await play({
      beforeReply: (p) => p.route(`/c/${UUID}?rid=${RID_A}`),
      beforeDone: (p) => p.route(`/c/${UUID}?rid=${RID_B}`),
    });
    expectOneReply(t);
  });

  it('e2. the id comes with the first ?rid=, which changes after the reply is done', async () => {
    const t = await play({
      whileStreaming: (p) => p.route(`/c/${UUID}?rid=${RID_A}`),
      afterDone: (p) => p.route(`/c/${UUID}?rid=${RID_B}`),
    });
    expectOneReply(t);
  });

  describe('f. the page draws the user and reply elements again when the address changes (same text)', () => {
    it.each([false, true])('before the reply (new ids: %s)', async (newIds) => {
      const t = await play({
        beforeReply: (p) => {
          p.route(`/c/${UUID}`);
          p.redraw(newIds);
        },
      });
      expectOneReply(t);
    });

    it.each([false, true])('while the reply streams (new ids: %s)', async (newIds) => {
      const t = await play({
        whileStreaming: (p) => {
          p.route(`/c/${UUID}`);
          p.redraw(newIds);
        },
      });
      expectOneReply(t);
    });

    it.each([false, true])('after the last text (new ids: %s)', async (newIds) => {
      const t = await play({
        beforeDone: (p) => {
          p.route(`/c/${UUID}`);
          p.redraw(newIds);
        },
      });
      expectOneReply(t);
    });

    it.each([false, true])('after the reply is done (new ids: %s)', async (newIds) => {
      const t = await play({
        afterDone: async (p) => {
          await tick(200);
          p.route(`/c/${UUID}`);
          p.redraw(newIds);
        },
      });
      expectOneReply(t);
    });
  });

  it('a reply in another conversation, opened before the id came, is never reported as this one\'s', async () => {
    const { page, tab: t, said } = await begin();
    await tick(500);
    await expect(said).resolves.toEqual({ ok: true });
    // The user opens another chat (its own, older messages) before the new chat got its id.
    const list = document.querySelector('[data-testid="chat-transcript-scroller"]');
    const other = document.createElement('div');
    other.id = 'response-00000000-0000-4000-8000-000000000091';
    other.setAttribute('data-user-message-row', '');
    const text = document.createElement('span');
    text.setAttribute('data-bubble-text', '');
    text.textContent = 'An older question of another chat.';
    other.append(text);
    list?.replaceChildren(other);
    page.route('/c/22222222-3333-4444-8555-666666666666');
    await tick(300);
    page.startReply();
    page.stream(REQUEST.slice('```galamay\n'.length, -4));
    page.finish();
    await tick(8000);
    expect(t.out.filter((o) => o.type === 'assistant_done')).toEqual([]);
  });
});
