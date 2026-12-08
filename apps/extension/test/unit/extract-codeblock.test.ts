// @vitest-environment jsdom
/**
 * Code blocks as the recorded chat sites draw them, read back byte for byte.
 * The language tag may be lost; the fence and every byte of the code may not.
 */
import { describe, expect, it } from 'vitest';
import { readCodeBlock, toMarkdown } from '../../src/content/extract.ts';
import type { CodeBlockRule } from '../../src/providers/spec.ts';

const NBSP = String.fromCharCode(0xa0);
/** The recorded escape check: a backslash-n as two characters, and an entity as literal text. */
const ESCAPES = String.raw`{"a":"line1\nline2","b":"<b>&amp;</b>"}`;
const CALL = '{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/Users/me/Downloads"}}]}';

function h(name: string, attrs: Record<string, string> = {}, children: Array<Node | string> = []): HTMLElement {
  const e = document.createElement(name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  for (const c of children) e.append(typeof c === 'string' ? document.createTextNode(c) : c);
  return e;
}

/** Code split into highlighter spans, as every site does. */
function highlighted(code: string): HTMLElement {
  const el = h('code');
  for (let i = 0; i < code.length; i += 7) el.append(h('span', { class: 'tok' }, [code.slice(i, i + 7)]));
  return el;
}

describe('readCodeBlock', () => {
  it('language from an attribute of the block; code from pre > code; header ignored', () => {
    const block = h('ms-code-block', { 'data-test-language': 'galamay' }, [
      h('div', { class: 'header' }, ['Galamay', h('button', {}, ['content_copy'])]),
      h('pre', {}, [highlighted(CALL)]),
    ]);
    const rule: CodeBlockRule = { block: 'ms-code-block', language: [{ attr: 'data-test-language' }] };
    expect(readCodeBlock(block, rule)).toEqual({ code: CALL, language: 'galamay' });
  });

  it('keeps the escape check exact: backslash-n stays two characters, the entity stays literal', () => {
    const block = h('div', { 'data-code-block': '' }, [h('pre', {}, [highlighted(ESCAPES)])]);
    const got = readCodeBlock(block, { block: '[data-code-block]' });
    expect(got?.code).toBe(ESCAPES);
    expect(got?.code.length).toBe(39);
  });

  it('prefers the exact code an attribute holds, when the site keeps one', () => {
    const block = h('div', { 'data-code-block': '' }, [
      h('div', { 'data-chatgpt-copy-code': ESCAPES }),
      h('pre', {}, [h('code', {}, ['drawn differently'])]),
    ]);
    const rule: CodeBlockRule = { block: '[data-code-block]', codeAttr: { selector: '[data-chatgpt-copy-code]', name: 'data-chatgpt-copy-code' } };
    expect(readCodeBlock(block, rule)?.code).toBe(ESCAPES);
  });

  it('language from a class prefix on pre or code', () => {
    const block = h('div', { class: 'segment-code' }, [
      h('span', { class: 'segment-code-lang' }, ['JSON']),
      h('pre', { class: 'language-json' }, [h('code', { class: 'language-json' }, [ESCAPES])]),
    ]);
    const rule: CodeBlockRule = { block: '.segment-code', language: [{ classPrefix: 'language-', selector: 'code' }] };
    expect(readCodeBlock(block, rule)).toEqual({ code: ESCAPES, language: 'json' });
  });

  it('language from a display label, lower-cased, with a suffix stripped; tried in order', () => {
    const block = h('div', { class: 'card' }, [
      h('i', { role: 'img', 'aria-label': 'galamay icon' }),
      h('pre', {}, [h('code', {}, ['x'])]),
    ]);
    const rule: CodeBlockRule = {
      block: '.card',
      language: [{ attr: 'data-missing' }, { attr: 'aria-label', selector: 'i[role="img"]', strip: '\\s*icon$' }],
    };
    expect(readCodeBlock(block, rule)?.language).toBe('galamay');
    const labelled = h('div', { class: 'card' }, [h('bdi', {}, ['Galamay']), h('pre', {}, [h('code', {}, ['x'])])]);
    expect(readCodeBlock(labelled, { block: '.card', language: [{ text: 'bdi' }] })?.language).toBe('galamay');
  });

  it('a label that is not a language word gives no tag rather than a wrong one', () => {
    const block = h('div', { class: 'card' }, [h('span', {}, ['Code snippet']), h('pre', {}, [h('code', {}, ['x'])])]);
    expect(readCodeBlock(block, { block: '.card', language: [{ text: 'span' }] })?.language).toBe('');
  });

  it('removes the one extra line break a site always adds', () => {
    const block = h('div', { class: 'shiki' }, [h('pre', {}, [h('code', {}, ['alpha\n[galamay results]\nomega\n'])])]);
    expect(readCodeBlock(block, { block: '.shiki', trimTrailingNewline: true })?.code).toBe('alpha\n[galamay results]\nomega');
    expect(readCodeBlock(block, { block: '.shiki' })?.code).toBe('alpha\n[galamay results]\nomega\n');
  });

  it('an editor that draws its own lines: put in order by their top, joined, no-break spaces made spaces', () => {
    const line = (top: number, text: string): HTMLElement => {
      const e = h('div', { class: 'view-line' }, [text]);
      e.style.top = `${top}px`;
      return e;
    };
    const block = h('pre', { class: 'qwen-markdown-code' }, [
      h('div', { class: 'header' }, ['galamay']),
      h('div', { class: 'view-lines' }, [line(40, 'omega'), line(0, 'alpha'), line(20, `[galamay${NBSP}results]`)]),
    ]);
    const rule: CodeBlockRule = {
      block: 'pre.qwen-markdown-code',
      code: '.qwen-markdown-code-body > code',
      lines: '.view-lines > .view-line',
      language: [{ text: '.header' }],
    };
    expect(readCodeBlock(block, rule)).toEqual({ code: 'alpha\n[galamay results]\nomega', language: 'galamay' });
  });

  it('the plain code element is preferred over drawn lines when both could be read', () => {
    const block = h('pre', { class: 'qwen-markdown-code' }, [
      h('div', { class: 'qwen-markdown-code-body' }, [h('code', {}, [ESCAPES])]),
    ]);
    const rule: CodeBlockRule = { block: 'pre.qwen-markdown-code', code: '.qwen-markdown-code-body > code', lines: '.view-line' };
    expect(readCodeBlock(block, rule)?.code).toBe(ESCAPES);
  });

  it('a block with nothing to read gives null', () => {
    expect(readCodeBlock(h('div', { class: 'card' }), { block: '.card', code: 'pre > code' })).toBeNull();
  });
});

describe('toMarkdown with a code block rule', () => {
  it('rebuilds the fence with the tag, and never reads the header or buttons into the text', () => {
    const root = h('div', {}, [
      h('p', {}, ['I will list the folder.']),
      h('ms-code-block', { 'data-test-language': 'galamay' }, [
        h('mat-expansion-panel-header', {}, ['code Galamay download content_copy expand_less']),
        h('div', {}, [h('pre', {}, [highlighted(CALL)])]),
      ]),
      h('p', {}, ['Waiting.']),
    ]);
    const rule: CodeBlockRule = { block: 'ms-code-block', language: [{ attr: 'data-test-language' }] };
    expect(toMarkdown(root, undefined, rule)).toBe(`I will list the folder.\n\n\`\`\`galamay\n${CALL}\n\`\`\`\n\nWaiting.`);
  });

  it('a block without its tag still gets a fence (the reader accepts an untagged fence holding calls)', () => {
    const root = h('div', {}, [h('code-block', {}, [h('div', { class: 'code-block-decoration' }, ['Code snippet']), h('pre', {}, [h('code', {}, [`${CALL}\n`])])])]);
    expect(toMarkdown(root, undefined, { block: 'code-block', trimTrailingNewline: true })).toBe(`\`\`\`\n${CALL}\n\`\`\``);
  });

  it('paragraphs with line breaks drawn as <br> keep each line', () => {
    const p = h('p');
    for (let i = 1; i <= 5; i++) {
      p.append(String(i));
      if (i < 5) p.append(h('br'));
    }
    expect(toMarkdown(h('div', {}, [p]))).toBe('1\n2\n3\n4\n5');
  });

  it('a fence longer than any run of backticks in the code', () => {
    const code = 'a ``` b';
    const root = h('div', {}, [h('div', { class: 'card' }, [h('pre', {}, [h('code', {}, [code])])])]);
    expect(toMarkdown(root, undefined, { block: '.card' })).toBe(`\`\`\`\`\n${code}\n\`\`\`\``);
  });
});

describe('lists and inline code as sites draw them', () => {
  const item = (text: string): HTMLElement => h('x-node', {}, [h('li', {}, [h('x-node', {}, [h('p', {}, [h('span', {}, [text])])])])]);

  it('list items wrapped in an element of their own, with a paragraph inside, get one marker each and no blank line', () => {
    const root = h('div', {}, [
      h('ul', {}, [item('Apple'), item('Banana')]),
      h('ol', { start: '3' }, [item('Red'), item('Blue')]),
    ]);
    expect(toMarkdown(root)).toBe('- Apple\n- Banana\n\n3. Red\n4. Blue');
  });

  it('a nested list stays under its item, and an ignored wrapper hides its items', () => {
    const nested = h('li', {}, ['outer', h('ul', {}, [h('li', {}, ['inner'])])]);
    expect(toMarkdown(h('div', {}, [h('ul', {}, [nested])]))).toBe('- outer\n\n  - inner');
    const hidden = h('ul', {}, [h('li', {}, ['shown']), h('div', { class: 'menu' }, [h('li', {}, ['hidden'])])]);
    expect(toMarkdown(h('div', {}, [hidden]), '.menu')).toBe('- shown');
  });

  it('a code block inside a list item is kept exactly', () => {
    const block = h('pre', {}, [h('code', { class: 'language-galamay' }, [CALL])]);
    expect(toMarkdown(h('div', {}, [h('ul', {}, [h('li', {}, [h('p', {}, ['Run this:']), block])])]))).toBe(
      `- Run this:\n\n\`\`\`galamay\n${CALL}\n\`\`\``,
    );
  });

  it('inline code drawn as a span the spec names is read in backticks', () => {
    const p = h('p', {}, [h('span', {}, ['call ']), h('span', { class: 'inline-code' }, ['fs.list']), h('span', {}, [' now'])]);
    expect(toMarkdown(h('div', {}, [p]), undefined, undefined, 'span.inline-code')).toBe('call `fs.list` now');
    expect(toMarkdown(h('div', {}, [p]))).toBe('call fs.list now');
  });
});
