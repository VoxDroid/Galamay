// @vitest-environment jsdom
/**
 * Grok draws the user's own text as markdown (seen live and in a saved page,
 * 2026-12-15): paragraphs as `p`, lists as `ul > li` with the markers gone,
 * and a fenced block as a code card with a `bdi` label (the language), a
 * "Copy code" button and `pre > code`, so the fence lines are not in the text
 * and the label is. The row here is written by hand in that shape, with
 * made-up words; the spec reads it back as a reply is read and compares by
 * letters, so what Galamay sent and what the page shows are the same message.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { composeWithInstructions } from '../../src/content/instructions.ts';
import { grokProvider } from '../../src/providers/grok.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { looksLikeSent } from '../../src/shared/own-text.ts';

function h(name: string, attrs: Record<string, string> = {}, children: Array<Node | string> = []): HTMLElement {
  const e = document.createElement(name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  e.append(...children);
  return e;
}

const CODE = '{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/work"}}]}';

/** The block Galamay puts in front: a paragraph, a fenced example, a list, the end line. */
const BLOCK = [
  '[galamay instructions]',
  'Galamay is connected to this chat. Ask for tool calls in your reply and the results come back as the next message.',
  '',
  'To call tools, write one code block tagged galamay, like this:',
  '',
  '```galamay',
  CODE,
  '```',
  '',
  '- "calls" holds 1 to 50 calls. They run in order.',
  '- Use a forward slash in every path you write.',
  '[/galamay instructions]',
].join('\n');

const WORDS = 'Count the red boxes\nin the garden, please';

/** The row as the saved page draws a sent message: the text element holds `p`, the code card, `ul`, `p`. */
function userRow(): HTMLElement {
  const card = h('div', { 'data-markdown-code': '', 'data-code-card': '', dir: 'ltr' }, [
    h('div', {}, [
      h('div', { 'data-pdf-exclude': '' }),
      h('span', {}, [h('span', { 'data-base-ui-tooltip-trigger': '' }, [h('bdi', {}, ['Galamay'])])]),
      h('div', { 'data-pdf-exclude': '' }, [h('button', { type: 'button', 'aria-label': 'Copy code' }, [h('span', {}, ['Copy code'])])]),
    ]),
    h('pre', {}, [h('code', {}, [CODE])]),
  ]);
  const text = h('div', { 'data-bubble-text': '' }, [
    h('p', { dir: 'auto' }, ['[galamay instructions]', h('br'), 'Galamay is connected to this chat. Ask for tool calls in your reply and the results come back as the next message.']),
    h('p', { dir: 'auto' }, ['To call tools, write one code block tagged galamay, like this:']),
    card,
    h('ul', { dir: 'auto' }, [h('li', {}, ['"calls" holds 1 to 50 calls. They run in order.']), h('li', {}, ['Use a forward slash in every path you write.'])]),
    h('p', { dir: 'auto' }, ['[/galamay instructions]']),
    h('p', { dir: 'auto' }, ['Count the red boxes', h('br'), 'in the garden, please']),
  ]);
  return h('div', { id: 'response-00000000-0000-4000-8000-000000000001', 'data-user-message-row': '' }, [h('div', {}, [text])]);
}

let adapter: ChatAdapter | null = null;

afterEach(() => {
  adapter?.dispose();
  adapter = null;
});

function read(spec: ProviderSpec, row: Element): { text: string; key: string } {
  adapter = new ChatAdapter(spec, window);
  const a = adapter as unknown as { userTextOf(el: Element): string; textKey(s: string): string };
  const text = a.userTextOf(row);
  return { text, key: a.textKey(text) };
}

function keyOf(spec: ProviderSpec, s: string): string {
  const a = new ChatAdapter(spec, window) as unknown as { textKey(s: string): string };
  return a.textKey(s);
}

describe('Grok reads its own user text as markdown', () => {
  it('the spec says so, and leaves out what is not the user\'s text', () => {
    expect(grokProvider.userText).toEqual({ selector: '[data-bubble-text]', markdown: true, ignore: '[data-no-copy], [data-pdf-exclude], button' });
    expect(grokProvider.ownTextMatch).toBe('letters');
  });

  it('the code card is read back as a fence with the label as its tag, the button words and the list markers are not in the way', () => {
    const row = userRow();
    document.body.replaceChildren(row);
    const { text } = read(grokProvider, row);
    expect(text).toContain(`\`\`\`galamay\n${CODE}\n\`\`\``);
    expect(text).not.toContain('Copy code');
    expect(text).toContain('- "calls" holds 1 to 50 calls.');
    expect(text.startsWith('[galamay instructions]\nGalamay is connected')).toBe(true);
    expect(text.endsWith('Count the red boxes\nin the garden, please')).toBe(true);
  });

  it('a part marked as not copyable, and a part marked for the export only, are left out', () => {
    const row = userRow();
    row.querySelector('[data-bubble-text]')?.append(h('div', { 'data-no-copy': '' }, ['not the user words']), h('span', { 'data-pdf-exclude': '' }, ['export only']));
    document.body.replaceChildren(row);
    const { text } = read(grokProvider, row);
    expect(text).not.toContain('not the user words');
    expect(text).not.toContain('export only');
  });

  it('the page text has the same key as the text Galamay sent (the block, a blank line, the user\'s words)', () => {
    const row = userRow();
    document.body.replaceChildren(row);
    const sent = composeWithInstructions(BLOCK, WORDS);
    const { key } = read(grokProvider, row);
    expect(key).toBe(keyOf(grokProvider, sent));
  });

  it('read as one plain text (the spec before) the key differs, and only the tolerant rule would tell it is the same message', () => {
    const row = userRow();
    document.body.replaceChildren(row);
    const old: ProviderSpec = { ...grokProvider, userText: { selector: '[data-bubble-text]' } };
    delete (old as { ownTextMatch?: unknown }).ownTextMatch;
    const sent = composeWithInstructions(BLOCK, WORDS);
    const plain = read(old, row);
    expect(plain.text).toContain('Galamay');
    expect(plain.text).toContain('Copy code');
    expect(plain.key).not.toBe(keyOf(old, sent));
    expect(looksLikeSent(plain.text, sent)).toBe(true);
  });
});
