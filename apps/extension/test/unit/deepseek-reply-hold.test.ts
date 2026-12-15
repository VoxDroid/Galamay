// @vitest-environment jsdom
/**
 * DeepSeek: a reply is not reported while its code box has no code in it.
 * Seen live (2026-12-15): the stop control had gone and the action bar was
 * there, but the box of the reply was still empty, and an empty block went to
 * the app. The page here is built the way the recorded DeepSeek page is (a
 * virtual list of items, the round send and stop control), with the real spec.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { deepSeekProvider as spec } from '../../src/providers/deepseek.ts';
import { ChatAdapter, EMPTY_BLOCK_WAIT_MS, REPLY_SETTLE_MS, type Reply } from '../../src/content/adapter.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { $, flush, load } from './provider-fixtures.ts';

const ROUND = 'div[role="button"].ds-button--circle';
const CALL = '{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/Users/me/Downloads"}}]}';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
});

let adapter: ChatAdapter | null = null;

function frag(html: string): Node[] {
  const body = new DOMParser().parseFromString(html, 'text/html').body;
  return Array.from(body.childNodes).map((n) => document.importNode(n, true));
}
const box = (): HTMLTextAreaElement => $('textarea[name="search"]') as HTMLTextAreaElement;
const tick = async (ms: number): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
};

/** The page as it behaves live: Send adds the user's turn, and the round control shows the spinner. */
function livePage(): void {
  const round = $(ROUND);
  box().addEventListener('input', () => round.classList.toggle('ds-button--disabled', box().value.trim() === ''));
  round.addEventListener('click', () => {
    const text = box().value;
    let list = document.querySelector('.ds-virtual-list-visible-items');
    if (list === null) {
      const outer = document.createElement('div');
      outer.className = 'ds-virtual-list';
      outer.replaceChildren(...frag('<div class="ds-virtual-list-items"><div class="ds-virtual-list-visible-items"></div></div>'));
      document.body.prepend(outer);
      list = outer.querySelector('.ds-virtual-list-visible-items');
    }
    const item = document.createElement('div');
    item.setAttribute('data-virtual-list-item-key', `-${list?.children.length ?? 0}`);
    item.replaceChildren(...frag('<div class="ds-message"><div><div class="ds-collapsible-text"><div><span></span></div></div></div></div>'));
    const span = item.querySelector('span');
    if (span) span.textContent = text;
    list?.append(item);
    box().value = '';
    round.replaceChildren(...frag('<div class="ds-loading"><svg></svg></div>'));
    round.classList.add('ds-button--disabled');
  });
}

/** The reply item of the page: a code box (empty until `fill`), and the action bar only once `finish` runs. */
function addReply(
  withBox: boolean,
  text = 'Here is the answer.',
): { item: Element; fill: (code: string) => void; finish: () => void; stop: () => void } {
  const list = $('.ds-virtual-list-visible-items');
  const item = document.createElement('div');
  item.setAttribute('data-virtual-list-item-key', `-${list.children.length}`);
  const html = withBox
    ? '<div class="ds-message"><div class="ds-markdown"><div class="md-code-block"><div class="md-code-block-banner-wrap"><div class="md-code-block-banner"><div><div><span>galamay</span></div><div><div role="button"><span>Copy</span></div></div></div></div></div><pre></pre></div></div></div>'
    : `<div class="ds-message"><div class="ds-markdown"><p class="ds-markdown-paragraph"><span></span></p></div></div>`;
  item.replaceChildren(...frag(html));
  if (!withBox) {
    const span = item.querySelector('span');
    if (span) span.textContent = text;
  }
  list.append(item);
  // The reply is being written: the round control is enabled with an empty composer.
  const round = $(ROUND);
  round.replaceChildren(...frag('<svg></svg>'));
  round.classList.remove('ds-button--disabled');
  return {
    item,
    fill: (code) => {
      const pre = item.querySelector('pre');
      const span = document.createElement('span');
      span.textContent = code;
      pre?.replaceChildren(span);
    },
    stop: () => round.classList.add('ds-button--disabled'),
    finish: () => {
      // The control goes back to disabled Send, and the action bar is drawn.
      round.classList.add('ds-button--disabled');
      const bar = document.createElement('div');
      bar.replaceChildren(...frag('<div aria-label="Read aloud" role="button"></div>'));
      item.append(bar);
    },
  };
}

interface Run {
  a: ChatAdapter;
  done: Reply[];
  trace: () => string[];
}

async function begin(over: ProviderSpec = spec): Promise<Run> {
  load('deepseek', 'idle', '/');
  livePage();
  const done: Reply[] = [];
  const a = new ChatAdapter(over, window, { onDone: (d) => done.push(d) });
  adapter = a;
  a.start();
  const sent = a.send('List the files');
  await flush();
  await tick(50);
  await expect(sent).resolves.toEqual({ ok: true });
  return { a, done, trace: () => a.traceList().map((e) => e.text) };
}

describe('DeepSeek: a reply with an empty code box is not reported', () => {
  it('the box is empty when the stop control goes and the action bar comes, and fills 2 s later: one reply, with the whole call', async () => {
    const { done, trace } = await begin();
    const r = addReply(true);
    await flush();
    await tick(500);
    r.finish();
    await flush();
    await tick(1900);
    expect(done).toEqual([]);
    expect(trace()).toContain('reply_held why=empty_block');
    r.fill(CALL);
    await flush();
    // The text must then hold still for the settle time.
    await tick(REPLY_SETTLE_MS - 100);
    expect(done).toEqual([]);
    await tick(300);
    expect(done).toEqual([{ turn: 1, text: `\`\`\`galamay\n${CALL}\n\`\`\``, complete: true }]);
    // Nothing more comes, later or on any other look at the page.
    await tick(30_000);
    expect(done).toHaveLength(1);
    expect(trace().filter((x) => x.startsWith('reply_held'))).toHaveLength(1);
    expect(trace().filter((x) => x.startsWith('reply_reported'))).toHaveLength(1);
    expect(trace().find((x) => x.startsWith('reply_reported'))).toMatch(/waited=[1-9][0-9]+$/);
  });

  it('a box that is white space only counts as empty', async () => {
    const { done } = await begin();
    const r = addReply(true);
    await flush();
    r.fill('\n  \n');
    r.finish();
    await flush();
    await tick(5000);
    expect(done).toEqual([]);
    r.fill(CALL);
    await flush();
    await tick(REPLY_SETTLE_MS + 100);
    expect(done).toHaveLength(1);
    expect(done[0]?.text).toBe(`\`\`\`galamay\n${CALL}\n\`\`\``);
  });

  it('a reply with no code box is reported after the settle time, no later', async () => {
    const { done, trace } = await begin();
    const r = addReply(false);
    await flush();
    await tick(300);
    r.finish();
    await flush();
    await tick(spec.settleMs - 100);
    expect(done).toEqual([]);
    await tick(200);
    expect(done).toEqual([{ turn: 1, text: 'Here is the answer.', complete: true }]);
    expect(spec.settleMs).toBeLessThanOrEqual(REPLY_SETTLE_MS);
    expect(trace().some((x) => x.startsWith('reply_held'))).toBe(false);
    expect(trace().find((x) => x.startsWith('reply_reported'))).toMatch(/waited=0$/);
  });

  it('a box that stays empty is reported as it is after the upper bound, once', async () => {
    const { done, trace } = await begin();
    const r = addReply(true);
    await flush();
    r.finish();
    await flush();
    // The bound counts from the first hold, which comes after the settle time of the site.
    await tick(EMPTY_BLOCK_WAIT_MS - 1000);
    expect(done).toEqual([]);
    await tick(spec.settleMs + 1500);
    expect(done).toHaveLength(1);
    expect(done[0]?.text).toBe('```galamay\n\n```');
    await tick(30_000);
    expect(done).toHaveLength(1);
    const reported = trace().find((x) => x.startsWith('reply_reported')) ?? '';
    const waited = Number(/waited=(\d+)$/.exec(reported)?.[1]);
    expect(waited).toBeGreaterThanOrEqual(EMPTY_BLOCK_WAIT_MS);
    expect(waited).toBeLessThan(EMPTY_BLOCK_WAIT_MS + 1000);
  });

  it('the action bar of an earlier reply does not finish the reply that is followed', async () => {
    const { a, done } = await begin();
    const first = addReply(false, 'First answer.');
    await flush();
    first.finish();
    await flush();
    await tick(2000);
    expect(done.map((d) => d.text)).toEqual(['First answer.']);
    // A second message: its reply is written, and its own action bar is not drawn yet.
    const sent = a.send('And again');
    await flush();
    await tick(50);
    await expect(sent).resolves.toEqual({ ok: true });
    const second = addReply(false, 'Second answer.');
    await flush();
    $(ROUND).classList.add('ds-button--disabled');
    await flush();
    await tick(10_000);
    expect(done.map((d) => d.text)).toEqual(['First answer.']);
    second.finish();
    await flush();
    await tick(spec.settleMs + 100);
    expect(done.map((d) => d.text)).toEqual(['First answer.', 'Second answer.']);
  });

  it('the trace says how long the text was and where the marker was found', async () => {
    const { trace } = await begin();
    const r = addReply(false, 'Short.');
    await flush();
    r.finish();
    await flush();
    await tick(2000);
    expect(trace()).toContain('done_marker turn=1 chars=6 in=reply');
  });
});

describe('a site without settleAfterDone: text that changes after the reply looked finished holds the report', () => {
  const plain: ProviderSpec = { ...spec, settleAfterDone: false, settleMs: 300 };

  it('the text is changed 200 ms after the stop control went: reported once it has been the same for the settle time', async () => {
    const { done, trace } = await begin(plain);
    const r = addReply(false, 'Half of it');
    await flush();
    // The stop control goes; the action bar is not drawn yet.
    r.stop();
    await flush();
    await tick(200);
    // The page types out the rest of the text, after it looked finished.
    const span = $('.ds-markdown span');
    span.textContent = 'Half of it, and the rest.';
    await flush();
    await tick(300);
    r.finish();
    await flush();
    await tick(REPLY_SETTLE_MS - 400);
    expect(done).toEqual([]);
    expect(trace()).toContain('reply_held why=changing');
    await tick(400);
    expect(done).toEqual([{ turn: 1, text: 'Half of it, and the rest.', complete: true }]);
    expect(trace().filter((x) => x.startsWith('reply_held'))).toHaveLength(1);
  });

  it('a text that keeps changing is reported as it is after the upper bound', async () => {
    const { done } = await begin(plain);
    const r = addReply(false, 'x');
    await flush();
    r.stop();
    r.finish();
    await flush();
    const span = $('.ds-markdown span');
    for (let i = 0; i < 40; i++) {
      await tick(600);
      span.textContent = `x${'y'.repeat(i)}`;
      await flush();
    }
    expect(done).toHaveLength(1);
  });
});
