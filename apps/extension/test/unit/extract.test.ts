// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { toMarkdown, toPlainText } from '../../src/content/extract.ts';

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
