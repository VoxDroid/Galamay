// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { readEditable, toMarkdown, toPlainText } from '../../src/content/extract.ts';

function el(build: (d: Document) => Node[]): HTMLElement {
  const root = document.createElement('div');
  root.append(...build(document));
  return root;
}

function tag(d: Document, name: string, children: Array<Node | string> = [], cls?: string): HTMLElement {
  const e = d.createElement(name);
  if (cls) e.className = cls;
  for (const c of children) e.append(typeof c === 'string' ? d.createTextNode(c) : c);
  return e;
}

describe('toMarkdown', () => {
  it('rebuilds a galamay call block with its language tag', () => {
    const json = '{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/Users/me"}}]}';
    const root = el((d) => [
      tag(d, 'p', ['I will list the folder.']),
      tag(d, 'pre', [tag(d, 'code', [json], 'language-galamay')]),
      tag(d, 'p', ['Waiting for results.']),
    ]);
    expect(toMarkdown(root)).toBe(`I will list the folder.\n\n\`\`\`galamay\n${json}\n\`\`\`\n\nWaiting for results.`);
  });

  it('keeps code exactly, including blank lines and trailing spaces', () => {
    const code = 'a  \n\n\n\nb';
    const root = el((d) => [tag(d, 'pre', [tag(d, 'code', [code])])]);
    expect(toMarkdown(root)).toBe(`\`\`\`\n${code}\n\`\`\``);
  });

  it('reads a table row by row, with its empty cells, also where a site puts a box in each cell', () => {
    const row = (d: Document, name: string, cells: string[]): HTMLElement =>
      tag(d, 'tr', cells.map((c) => tag(d, name, [tag(d, 'div', c === '' ? [] : [tag(d, 'span', [c])])])));
    const root = el((d) => [
      tag(d, 'p', ['Prices:']),
      tag(d, 'table', [tag(d, 'thead', [row(d, 'th', ['Fruit', 'Colour', 'Price'])]), tag(d, 'tbody', [row(d, 'td', ['Apple', 'Red, or a|b', '1.00']), row(d, 'td', ['Banana', '', '2.50'])])]),
      tag(d, 'p', ['Done.']),
    ]);
    expect(toMarkdown(root)).toBe('Prices:\n\n| Fruit | Colour | Price |\n| --- | --- | --- |\n| Apple | Red, or a\\|b | 1.00 |\n| Banana |  | 2.50 |\n\nDone.');
  });

  it('keeps a call block that stands in a table on lines of its own', () => {
    const json = '{"calls":[]}';
    const root = el((d) => [tag(d, 'table', [tag(d, 'tr', [tag(d, 'td', ['1']), tag(d, 'td', [tag(d, 'pre', [tag(d, 'code', [json], 'language-galamay')])])])])]);
    expect(toMarkdown(root)).toBe(`1\n\n\`\`\`galamay\n${json}\n\`\`\``);
  });

  it('uses a longer fence when the code contains backticks', () => {
    const root = el((d) => [tag(d, 'pre', [tag(d, 'code', ['```inner```'], 'language-md')])]);
    expect(toMarkdown(root)).toBe('````md\n```inner```\n````');
  });

  it('handles lists, headings, inline code, emphasis and line breaks', () => {
    const root = el((d) => [
      tag(d, 'h2', ['Plan']),
      tag(d, 'ul', [tag(d, 'li', ['one']), tag(d, 'li', ['two ', tag(d, 'code', ['x'])])]),
      tag(d, 'ol', [tag(d, 'li', ['first']), tag(d, 'li', ['second'])]),
      tag(d, 'p', [tag(d, 'strong', ['bold']), ' and ', tag(d, 'em', ['it']), tag(d, 'br'), 'next']),
    ]);
    expect(toMarkdown(root)).toBe('## Plan\n\n- one\n- two `x`\n\n1. first\n2. second\n\n**bold** and *it*\nnext');
  });

  it('skips buttons, scripts and ignored elements', () => {
    const root = el((d) => [
      tag(d, 'p', ['text']),
      tag(d, 'button', ['Copy']),
      tag(d, 'script', ['alert(1)']),
      tag(d, 'div', ['toolbar'], 'actions'),
    ]);
    expect(toMarkdown(root, '.actions')).toBe('text');
  });

  it('does not let page text forge code-block placeholders', () => {
    const root = el((d) => [tag(d, 'p', ['\uE0000\uE000 sneaky']), tag(d, 'pre', [tag(d, 'code', ['real'])])]);
    expect(toMarkdown(root)).toBe('0 sneaky\n\n```\nreal\n```');
  });
});

describe('toPlainText', () => {
  it('reads text and skips ignored parts', () => {
    const root = el((d) => [tag(d, 'span', ['hello ']), tag(d, 'span', ['x'], 'skip'), tag(d, 'span', ['world'])]);
    expect(toPlainText(root)).toBe('hello xworld');
    expect(toPlainText(root, '.skip')).toBe('hello world');
  });
});

describe('readEditable', () => {
  const p = (d: Document, ...kids: Array<Node | string>): HTMLElement => tag(d, 'p', kids);
  const br = (d: Document): HTMLElement => d.createElement('br');

  it('reads one paragraph per line, empty paragraphs as blank lines', () => {
    const root = el((d) => [p(d, '[galamay results]'), p(d, br(d)), p(d, br(d)), p(d, '  indented'), p(d, br(d))]);
    expect(readEditable(root)).toBe('[galamay results]\n\n\n  indented\n');
  });

  it('keeps leading and trailing blank lines and spaces', () => {
    const root = el((d) => [p(d, br(d)), p(d, ' a '), p(d, br(d)), p(d, br(d))]);
    expect(readEditable(root)).toBe('\n a \n\n');
  });

  it('reads <br> inside a paragraph as a line break', () => {
    const root = el((d) => [p(d, 'one', br(d), 'two'), p(d, 'three')]);
    expect(readEditable(root)).toBe('one\ntwo\nthree');
  });

  it('reads plain text without blocks as is', () => {
    const root = el((d) => [d.createTextNode('a'), br(d), d.createTextNode('b')]);
    expect(readEditable(root)).toBe('a\nb');
  });

  it('does not add lines for wrapper blocks', () => {
    const root = el((d) => [tag(d, 'ul', [tag(d, 'li', ['x']), tag(d, 'li', ['y'])])]);
    expect(readEditable(root)).toBe('x\ny');
  });

  it('keeps characters outside the basic plane', () => {
    const root = el((d) => [p(d, '\u{1D11E}\u{20BB7}')]);
    expect(readEditable(root)).toBe('\u{1D11E}\u{20BB7}');
  });
});