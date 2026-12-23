// @vitest-environment jsdom
/**
 * A call the AI wrote must come out of the page exactly as written, or be
 * refused as unreadable: code boxes with gutters, buttons and highlighter
 * spans, calls inside lists, tables and quotes, boxes a site draws again,
 * and selectors or page parts that are not there.
 */
import { describe, expect, it } from 'vitest';
import {
  codeLost,
  firstTextLine,
  keepWholeCode,
  readCodeBlock,
  readCodeBox,
  readEditable,
  readReply,
  toMarkdown,
  toPlainText,
} from '../../src/content/extract.ts';
import type { CodeBlockRule, ProviderSpec } from '../../src/providers/spec.ts';

const CALL = '{"calls":[{"id":"c1","tool":"fs.write","args":{"path":"C:/x/a.txt","content":"a  b\\n$x$ **bold** <i> &amp; | `t`"}}]}';
/** Not a selector: the browser throws on it. */
const BROKEN = 'div[';

function h(name: string, attrs: Record<string, string> = {}, children: Array<Node | string> = []): HTMLElement {
  const e = document.createElement(name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  for (const c of children) e.append(typeof c === 'string' ? document.createTextNode(c) : c);
  return e;
}

const root = (...children: Array<Node | string>): HTMLElement => h('div', {}, children);
const pre = (code: string, language = 'galamay'): HTMLElement => h('pre', {}, [h('code', { class: `language-${language}` }, [code])]);
const fenced = (code: string, language = 'galamay'): string => `\`\`\`${language}\n${code}\n\`\`\``;

/** The reply's markdown, and whether a code box in it could not be read. */
function read(el: Element, spec: Partial<ProviderSpec>): { text: string; unread: boolean } {
  let unread = false;
  const text = readReply(el, { extract: 'markdown', ...spec }, () => {
    unread = true;
  });
  return { text, unread };
}

describe('a code box with things drawn around the code', () => {
  const rule: CodeBlockRule = { block: '.box', code: 'pre > code' };

  it('takes neither the line numbers beside the code, nor the header, nor the copy button', () => {
    const box = h('div', { class: 'box' }, [
      h('div', { class: 'head' }, ['galamay', h('button', {}, ['Copy'])]),
      h('div', { class: 'gutter' }, [h('span', {}, ['1']), h('span', {}, ['2'])]),
      h('pre', {}, [h('code', {}, [h('span', {}, [CALL.slice(0, 9)]), document.createComment('x'), h('span', {}, [h('span', {}, [CALL.slice(9)])])])]),
    ]);
    expect(toMarkdown(root(box), undefined, rule)).toBe(`\`\`\`\n${CALL}\n\`\`\``);
  });

  it('keeps tabs, trailing spaces, blank lines and carriage returns of the code as they are', () => {
    const code = 'a \t\r\n\n\n\nb  ';
    expect(toMarkdown(root(h('p', {}, ['x']), pre(code, 'text')))).toBe(`x\n\n\`\`\`text\n${code}\n\`\`\``);
  });

  it('formulas drawn around a call leave the call as it was', () => {
    const math = h('span', { class: 'katex' }, [h('math', {}, [h('mi', {}, ['x'])]), h('span', { 'aria-hidden': 'true' }, ['x'])]);
    const got = toMarkdown(root(h('p', {}, ['Area ', math]), pre(CALL)), '[aria-hidden="true"]');
    expect(got).toBe(`Area x\n\n${fenced(CALL)}`);
  });

  it('keeps a call that follows text in a list item, at any depth, on lines of its own', () => {
    const inner = h('ol', {}, [h('li', {}, ['now:', pre(CALL)])]);
    const got = toMarkdown(root(h('ul', {}, [h('li', {}, ['outer', inner])])));
    expect(got.split('\n')).toContain('```galamay');
    expect(got.split('\n')).toContain(CALL);
  });

  it('keeps the fence on a line of its own when the call box is the first thing in a list item', () => {
    const got = toMarkdown(root(h('ol', {}, [h('li', {}, [pre(CALL)])])));
    expect(got.split('\n')).toContain('```galamay');
  });

  it('keeps a call in a table cell out of the table, byte for byte, also for a box the rule names', () => {
    const box = h('div', { class: 'box' }, [h('div', { class: 'pre' }, [h('code', {}, [CALL])])]);
    const table = h('table', {}, [h('tr', {}, [h('td', {}, ['1']), h('td', {}, [box])])]);
    const got = toMarkdown(root(table), undefined, { block: '.box', code: 'code' });
    expect(got).toBe(`1\n\n\`\`\`\n${CALL}\n\`\`\``);
  });

  it('a box of the rule that holds no code yet is read as what stands on the page', () => {
    expect(toMarkdown(root(h('div', { class: 'box' }, [h('p', {}, ['loading'])])), undefined, rule)).toBe('loading');
  });

  it('does not take an editor line or a code element that stands for the box itself', () => {
    const box = h('code', { class: 'box' }, [CALL]);
    expect(readCodeBlock(box, { block: '.box', code: '.box' })).toEqual({ code: CALL, language: '' });
    // Without a rule of its own, the box itself is never its own code element.
    expect(readCodeBlock(h('pre', { class: 'box' }), { block: '.box' })).toBeNull();
  });
});

describe('a selector the browser does not take', () => {
  const box = (): HTMLElement => h('div', { class: 'box lang-x other' }, [h('b', {}, ['Galamay']), pre(CALL)]);

  it('costs the language tag, never the code', () => {
    for (const language of [
      [{ attr: 'data-x', selector: BROKEN }],
      [{ classPrefix: 'language-', selector: BROKEN }],
      [{ classPrefix: 'language-', selector: '.missing' }],
      [{ classPrefix: 'language-', selector: 'b' }],
      [{ text: BROKEN }],
      [{ text: '.missing' }],
    ]) {
      expect(readCodeBlock(box(), { block: '.box', language }), JSON.stringify(language)).toEqual({ code: CALL, language: '' });
    }
    // A strip pattern that is none leaves the label as it is.
    expect(readCodeBlock(box(), { block: '.box', language: [{ text: 'b', strip: '(' }] })?.language).toBe('galamay');
    expect(readCodeBlock(box(), { block: '.box', language: [{ classPrefix: 'lang-', strip: '' }] })?.language).toBe('x');
  });

  it('for the drawn lines of an editor gives no code rather than a guess', () => {
    expect(readCodeBlock(h('div', { class: 'box' }, ['x']), { block: '.box', code: '.none', lines: BROKEN })).toBeNull();
    expect(readCodeBlock(h('div', { class: 'box' }, ['x']), { block: '.box', code: '.none', lines: '.line' })).toBeNull();
  });

  it('for the box, the parts to leave out or the content leaves the reply readable', () => {
    const reply = root(box());
    expect(toMarkdown(reply, BROKEN, { block: BROKEN })).toBe(`**Galamay**\n\n${fenced(CALL)}`);
    expect(read(reply, { assistantContent: BROKEN }).text).toBe('');
    expect(read(reply, { assistantContent: BROKEN, assistantContentAll: true }).text).toBe('');
    const table = root(h('table', {}, [h('tr', {}, [h('td', {}, ['a']), h('td', {}, ['b'])])]));
    // A table that cannot be checked for code boxes is not drawn as a table.
    expect(toMarkdown(table, undefined, { block: BROKEN })).toBe('ab');
    expect(() => keepWholeCode(reply, { block: BROKEN, redrawn: { editor: '.editor', writing: '.writing' } })).not.toThrow();
  });
});

describe('one code box asked for on its own', () => {
  it('reads the plain pre of a box no rule names, with its language', () => {
    expect(readCodeBox(h('div', {}, [pre(CALL)]))).toEqual({ code: CALL, language: 'galamay' });
    expect(readCodeBox(h('pre', { 'data-language': ' json ' }, ['{}']))).toEqual({ code: '{}', language: 'json' });
    expect(readCodeBox(h('pre', { class: 'x lang-sh' }, ['ls']))).toEqual({ code: 'ls', language: 'sh' });
  });

  it('is nothing for a box without code', () => {
    expect(readCodeBox(h('div', {}, ['words']))).toBeNull();
    expect(readCodeBox(h('div', { class: 'box' }), { block: '.box' })).toBeNull();
  });
});

describe('a box the site draws again with an editor', () => {
  const rule: CodeBlockRule = {
    block: '.box',
    code: '.body > code',
    language: [{ text: '.head' }],
    trimTrailingNewline: true,
    redrawn: { editor: '.editor', writing: '.writing', lines: BROKEN },
  };
  const box = (code: string | null, language = 'galamay', writing = false): HTMLElement =>
    h('div', { class: 'box' }, [
      h('div', { class: 'head' }, [language]),
      h('div', { class: writing ? 'body writing' : 'body' }, code === null ? [] : [h('code', {}, [code])]),
    ]);
  const body = (el: Element): Element => {
    const found = el.querySelector('.body');
    if (!found) throw new Error('no body');
    return found;
  };

  it('keeps the whole text while the code element has gone and the editor is not there yet', () => {
    const el = box(`${CALL}\n`);
    expect(readCodeBlock(el, rule)).toEqual({ code: CALL, language: 'galamay' });
    body(el).replaceChildren();
    expect(readCodeBlock(el, rule)).toEqual({ code: CALL, language: 'galamay' });
    expect(codeLost(el, rule)).toBe(false);
    body(el).replaceChildren(h('div', { class: 'editor' }));
    expect(readCodeBlock(el, rule)).toEqual({ code: CALL, language: 'galamay' });
  });

  it('is unreadable when the code element goes while the code was still written', () => {
    const el = box('{"calls":[', 'galamay', true);
    readCodeBlock(el, rule);
    body(el).replaceChildren();
    expect(readCodeBlock(el, rule)).toEqual({ code: '', language: 'galamay', unread: true });
  });

  it('does not give one language the text kept under another', () => {
    const el = box('rm a', 'bash');
    readCodeBlock(el, rule);
    body(el).replaceChildren();
    const head = el.querySelector('.head');
    if (head) head.textContent = 'galamay';
    expect(readCodeBlock(el, rule)).toEqual({ code: '', language: 'galamay', unread: true });
  });

  it('only a box of the rule, drawn again, can be lost', () => {
    const redrawn = h('div', { class: 'box' }, [h('div', { class: 'editor' })]);
    expect(codeLost(redrawn, rule)).toBe(true);
    expect(codeLost(redrawn, undefined)).toBe(false);
    expect(codeLost(redrawn, { block: '.box' })).toBe(false);
    expect(codeLost(h('div', {}, [h('div', { class: 'editor' })]), rule)).toBe(false);
  });

  it('is refused inside a quote as well as outside it', () => {
    const lost = h('div', { class: 'box' }, [h('div', { class: 'editor' })]);
    const spec = { codeBlock: rule };
    expect(read(root(lost), spec).unread).toBe(true);
  });

  it('says so when the box it cannot read stands in a quote', () => {
    const lost = h('div', { class: 'box' }, [h('div', { class: 'editor' })]);
    expect(read(root(h('blockquote', {}, [lost])), { codeBlock: rule }).unread).toBe(true);
  });
});

describe('the words around a call', () => {
  it('quotes every line of a quote, its code too', () => {
    const quote = h('blockquote', {}, [h('p', {}, ['said']), pre('a\nb', 'text')]);
    expect(toMarkdown(root(quote))).toBe('> said\n>\n> ```text\n> a\n> b\n> ```');
  });

  it('keeps the spaces at the ends of code lines in a quote', () => {
    expect(toMarkdown(root(h('blockquote', {}, [pre('a  \nb', 'text')])))).toBe('> ```text\n> a  \n> b\n> ```');
  });

  it('keeps a rule, a caption and a start number that is none', () => {
    const table = h('table', {}, [h('caption', {}, [' Sizes ']), h('tr', {}, [h('th', {}, ['a']), h('th', {}, ['b'])]), h('tr', {}, [h('td', {}, ['1'])])]);
    expect(toMarkdown(root(h('p', {}, ['top']), h('hr'), table))).toBe('top\n\n---\n\nSizes\n\n| a | b |\n| --- | --- |\n| 1 |  |');
    expect(toMarkdown(root(h('ol', { start: 'first' }, [h('li', {}, ['x'])])))).toBe('1. x');
  });

  it('reads nothing of comments, styles or pictures', () => {
    const got = toMarkdown(root('a', document.createComment('hidden'), h('style', {}, ['p{}']), h('svg', {}, ['icon']), h('template'), 'b'));
    expect(got).toBe('ab');
  });

  it('reads a reply in several content elements in page order, leaving out the empty ones', () => {
    const part = (...kids: Node[]): HTMLElement => h('div', { class: 'part' }, kids);
    const reply = root(part(h('p', {}, ['Run this:'])), part(), part(part(pre(CALL))));
    const spec = { assistantContent: '.part', assistantContentAll: true };
    expect(read(reply, spec).text).toBe(`Run this:\n\n${fenced(CALL)}`);
    // One content element, or none named: read as it is.
    expect(read(root(part(h('p', {}, ['one']))), spec).text).toBe('one');
    expect(read(part(h('p', {}, ['itself']), part(h('p', {}, ['inside']))), spec).text).toBe('itself\n\ninside');
    expect(read(root('plain'), { assistantContentAll: true }).text).toBe('plain');
    expect(read(root('plain'), { assistantContent: '' }).text).toBe('plain');
  });

  it('a reply without its content element has no text yet', () => {
    expect(read(root('frame'), { assistantContent: '.answer' }).text).toBe('');
    expect(read(root(h('div', { class: 'live' }, ['partly'])), { assistantContent: '', streamingContent: '.live' }).text).toBe('partly');
    expect(read(root('a', document.createComment('c'), h('i', { class: 'x' }, ['out']), 'b'), { extract: 'text', replyIgnore: '.x' }).text).toBe('ab');
    expect(toPlainText(root(' a '), '')).toBe('a');
  });

  it('finds the first line with words, or none', () => {
    expect(firstTextLine(root(h('span', {}, ['  \n ']), document.createComment('c'), h('p', {}, ['\n\n first \n second'])))).toBe('first');
    expect(firstTextLine(root(h('br'), '   '))).toBe('');
  });

  it('reads nothing of comments and scripts in the message box, and a last line break only keeps a line', () => {
    const box = root(h('p', {}, ['a', document.createComment('c'), h('script', {}, ['x']), h('style', {}, ['y']), h('template')]), h('p', {}, [h('br')]), h('p', {}, ['b', h('br')]));
    expect(readEditable(box)).toBe('a\n\nb');
    expect(readEditable(root('a', h('br')))).toBe('a\n');
  });
});

describe('the less usual ways a site draws code and text', () => {
  const lineStyled = (top: string | null, text: string): HTMLElement => h('div', { class: 'line', ...(top === null ? {} : { style: `top: ${top}` }) }, [text]);

  it('keeps drawn lines in page order where they carry no position', () => {
    const box = h('div', { class: 'box' }, [lineStyled('20px', 'second by top'), lineStyled(null, 'no top'), lineStyled('0px', 'first by top')]);
    expect(readCodeBlock(box, { block: '.box', code: '.none', lines: '.line' })?.code).toBe('second by top\nno top\nfirst by top');
    const same = h('div', { class: 'box' }, [lineStyled('0px', 'a'), lineStyled('0px', 'b')]);
    expect(readCodeBlock(same, { block: '.box', code: '.none', lines: '.line' })?.code).toBe('a\nb');
  });

  it('reads a box line by line without losing text that stands between the line elements', () => {
    const code = h('code', {}, [h('span', {}, ['{\n']), '\n', 'loose', h('span', {}, []), document.createComment('c'), h('span', {}, ['}'])]);
    const got = readCodeBlock(h('div', { class: 'box' }, [h('pre', {}, [code])]), { block: '.box', code: 'pre > code', linePerElement: true });
    expect(got?.code).toBe('{\nloose\n\n}');
  });

  it('takes the exact code from the attribute only where the site has one', () => {
    const rule: CodeBlockRule = { block: '.box', codeAttr: { selector: '.copy', name: 'data-code' } };
    for (const box of [h('div', { class: 'box' }, [pre(CALL)]), h('div', { class: 'box' }, [h('i', { class: 'copy' }), pre(CALL)])]) {
      expect(readCodeBlock(box, rule)?.code).toBe(CALL);
    }
  });

  it('uses a longer fence for code with backticks, also inside a sentence', () => {
    expect(toMarkdown(root(h('p', {}, [h('code', {}, ['a`b']), ' ', h('b', {}, ['x']), h('i', {}, ['y']), h('h6', {}, ['z'])])))).toBe('``a`b`` **x***y*\n\n###### z');
    expect(toMarkdown(root(pre('a\n', 'text')))).toBe(fenced('a', 'text'));
    expect(toMarkdown(root(h('pre', {}, ['no code element'])))).toBe('```\nno code element\n```');
  });

  it('a table of one column, or with no cells, is plain text', () => {
    expect(toMarkdown(root(h('table', {}, [h('tr', {}, [h('td', {}, ['only'])]), h('tr', {}, [h('th', {}, ['one'])])])))).toBe('only\n\none');
  });

  it('keeps the lines of a message box where blocks stand inside blocks or inline elements', () => {
    const box = root('before', h('span', {}, ['in', h('p', {}, [h('p', {}, ['nested'])])]), h('span', {}, [h('br')]), 'after');
    expect(readEditable(box)).toBe('beforein\nnested\n\nafter');
  });
});

describe('a redrawn box asked of the page', () => {
  const rule: CodeBlockRule = {
    block: '.box',
    language: [{ text: '.head' }],
    redrawn: { editor: '.editor', writing: '.writing', lines: '.view-line', fromPage: true },
  };
  /** A box with the editor in it, drawing `drawn`, whose page answers with `known`. */
  function box(drawn: string[], known: string | null): HTMLElement {
    const el = h('div', { class: 'box' }, [h('div', { class: 'head' }, ['galamay']), h('div', { class: 'editor' }, drawn.map((d) => h('div', { class: 'view-line' }, [d])))]);
    if (known !== null) el.addEventListener('galamay-code-ask', () => el.dispatchEvent(new CustomEvent('galamay-code', { detail: known })));
    return el;
  }

  it("takes the page's own text when every drawn line is in it", () => {
    expect(readCodeBlock(box(['{"calls":[', ']}'], '{"calls":[\n]}'), rule)).toEqual({ code: '{"calls":[\n]}', language: 'galamay' });
  });

  it("refuses the page's text when the editor draws a line that is not in it", () => {
    expect(readCodeBlock(box(['rm -r x'], 'ls x'), rule)).toEqual({ code: '', language: 'galamay', unread: true });
    expect(readCodeBlock(box(['rm'], null), rule)).toEqual({ code: '', language: 'galamay', unread: true });
  });

  it('gives a kept text the language it was read with when the box shows none any more', () => {
    const plain: CodeBlockRule = { block: '.box', language: [{ text: '.head' }], redrawn: { editor: '.editor', writing: '.writing' } };
    for (const editor of [true, false]) {
      const el = h('div', { class: 'box' }, [h('div', { class: 'head' }, ['json']), h('code', {}, ['{}'])]);
      keepWholeCode(root(el), plain);
      readCodeBlock(el, plain);
      el.replaceChildren(...(editor ? [h('div', { class: 'editor' })] : []));
      expect(readCodeBlock(el, plain), String(editor)).toEqual({ code: '{}', language: 'json' });
    }
  });

  it('keeps nothing for a site that draws no box again', () => {
    expect(() => keepWholeCode(root(pre('x')), { block: '.box' })).not.toThrow();
    expect(() => keepWholeCode(root(pre('x')), undefined)).not.toThrow();
  });
});

describe('a kept text and the label it gets later', () => {
  const rule: CodeBlockRule = { block: '.box', language: [{ text: '.head' }], redrawn: { editor: '.editor', writing: '.writing' } };
  const box = (): HTMLElement => h('div', { class: 'box' }, [h('div', { class: 'head' }), h('code', {}, ['{}'])]);
  const label = (el: Element, words: string): void => {
    const head = el.querySelector('.head');
    if (head) head.textContent = words;
  };

  it('takes the label that appeared after the text was read', () => {
    for (const editor of [true, false]) {
      const el = box();
      readCodeBlock(el, rule);
      el.querySelector('code')?.remove();
      if (editor) el.append(h('div', { class: 'editor' }));
      label(el, 'json');
      expect(readCodeBlock(el, rule), String(editor)).toEqual({ code: '{}', language: 'json' });
    }
  });

  it('does not count a code element emptied at the end of the reply as the whole text', () => {
    const el = box();
    el.append(h('i', { class: 'writing' }));
    readCodeBlock(el, rule);
    const code = el.querySelector('code');
    if (code) code.textContent = '';
    keepWholeCode(root(el), rule);
    code?.remove();
    expect(readCodeBlock(el, rule)).toEqual({ code: '', language: '', unread: true });
  });

  it('reads a top heading', () => {
    expect(toMarkdown(root(h('h1', {}, ['Title'])))).toBe('# Title');
  });

  it('keeps the words of inline code that holds the mark used for code boxes', () => {
    expect(toMarkdown(root(h('p', {}, [h('code', {}, ['\uE0007\uE000'])])))).toBe('`7`');
  });
});
