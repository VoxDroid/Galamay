/**
 * Reads a rendered reply back as markdown. Only the structure that matters to
 * the engine is rebuilt faithfully: fenced code blocks with their language
 * tag (tool calls live in a ```galamay block), paragraphs, line breaks, lists,
 * headings and inline code. Everything is read through `textContent` and
 * element names; nothing from the page is ever parsed as HTML.
 */

const BLOCKS = new Set([
  'P', 'DIV', 'SECTION', 'ARTICLE', 'HEADER', 'FOOTER', 'TABLE', 'THEAD', 'TBODY', 'TR', 'FIGURE', 'DETAILS', 'SUMMARY',
]);

function codeLanguage(pre: Element): string {
  const code = pre.querySelector('code') ?? pre;
  const holders = [code, pre];
  for (const el of holders) {
    const lang = el.getAttribute('data-language');
    if (lang) return lang.trim();
    for (const cls of Array.from(el.classList)) {
      const m = /^(?:language|lang)-(.+)$/.exec(cls);
      if (m?.[1]) return m[1];
    }
  }
  return '';
}

function fence(content: string): string {
  let ticks = '```';
  while (content.includes(ticks)) ticks += '`';
  return ticks;
}

export function toMarkdown(root: Element, ignore?: string): string {
  const out: string[] = [];
  const blocks: string[] = [];

  const walk = (node: Node, listDepth: number): void => {
    if (node.nodeType === 3) {
      // U+E000 marks code block placeholders below; it is removed from page text.
      out.push((node.nodeValue ?? '').replace(/\uE000/g, ''));
      return;
    }
    if (node.nodeType !== 1) return;
    const el = node as Element;
    if (ignore && el.matches(ignore)) return;
    const tag = el.tagName.toUpperCase();
    switch (tag) {
      case 'SCRIPT':
      case 'STYLE':
      case 'TEMPLATE':
      case 'BUTTON':
      case 'SVG':
        return;
      case 'BR':
        out.push('\n');
        return;
      case 'PRE': {
        let code = (el.querySelector('code') ?? el).textContent;
        if (!code.endsWith('\n')) code += '\n';
        const f = fence(code);
        blocks.push(`${f}${codeLanguage(el)}\n${code}${f}`);
        out.push(`\n\n\uE000${blocks.length - 1}\uE000\n\n`);
        return;
      }
      case 'CODE': {
        const t = el.textContent;
        const f = t.includes('`') ? '``' : '`';
        out.push(`${f}${t}${f}`);
        return;
      }
      case 'H1':
      case 'H2':
      case 'H3':
      case 'H4':
      case 'H5':
      case 'H6':
        out.push(`\n\n${'#'.repeat(Number(tag[1]))} `);
        el.childNodes.forEach((c) => walk(c, listDepth));
        out.push('\n\n');
        return;
      case 'UL':
      case 'OL': {
        out.push('\n');
        let n = Number(el.getAttribute('start') ?? '1');
        if (!Number.isFinite(n)) n = 1;
        for (const child of Array.from(el.children)) {
          if (child.tagName.toUpperCase() !== 'LI') continue;
          out.push(`\n${'  '.repeat(listDepth)}${tag === 'OL' ? `${n++}.` : '-'} `);
          child.childNodes.forEach((c) => walk(c, listDepth + 1));
        }
        out.push('\n\n');
        return;
      }
      case 'BLOCKQUOTE': {
        const inner = toMarkdown(el, ignore);
        out.push(`\n\n${inner.split('\n').map((l) => `> ${l}`).join('\n')}\n\n`);
        return;
      }
      case 'HR':
        out.push('\n\n---\n\n');
        return;
      case 'STRONG':
      case 'B':
        out.push('**');
        el.childNodes.forEach((c) => walk(c, listDepth));
        out.push('**');
        return;
      case 'EM':
      case 'I':
        out.push('*');
        el.childNodes.forEach((c) => walk(c, listDepth));
        out.push('*');
        return;
      default: {
        const block = BLOCKS.has(tag);
        if (block) out.push('\n\n');
        el.childNodes.forEach((c) => walk(c, listDepth));
        if (block) out.push('\n\n');
      }
    }
  };

  root.childNodes.forEach((c) => walk(c, 0));
  return out
    .join('')
    .replace(/\r\n/g, '\n')
    .replace(/[ \t]+\n/g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim()
    .replace(/\uE000(\d+)\uE000/g, (_m, i: string) => blocks[Number(i)] ?? '');
}

const EDITOR_BLOCKS = new Set(['P', 'DIV', 'LI', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6', 'PRE', 'BLOCKQUOTE', 'UL', 'OL']);

/**
 * Reads a rich-text composer (contenteditable) as the plain text it holds:
 * each block is a line, a <br> inside a block is a line break, and a <br>
 * that ends a block only keeps an empty line open (editors put one in empty
 * paragraphs). Nothing is trimmed: blank lines and spaces are part of the text.
 */
export function readEditable(root: Element): string {
  const lines: string[] = [];
  let cur: string | null = null;
  // Read through a function: `walk` changes `cur`, which narrowing does not see.
  const current = (): string | null => cur;
  const isBlock = (n: Node): boolean => n.nodeType === 1 && EDITOR_BLOCKS.has((n as Element).tagName.toUpperCase());
  const walk = (node: Node): void => {
    if (node.nodeType === 3) {
      cur = (cur ?? '') + (node.nodeValue ?? '');
      return;
    }
    if (node.nodeType !== 1) return;
    const tag = (node as Element).tagName.toUpperCase();
    if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'TEMPLATE') return;
    if (tag === 'BR') {
      const parent = node.parentNode;
      const endsBlock = node.nextSibling === null && parent !== null && parent !== root && isBlock(parent);
      if (endsBlock) cur ??= '';
      else {
        lines.push(cur ?? '');
        cur = '';
      }
      return;
    }
    if (isBlock(node)) {
      if (cur !== null) lines.push(cur);
      cur = null;
      const before = lines.length;
      node.childNodes.forEach(walk);
      // An empty block is an empty line; a block made only of inner blocks adds none of its own.
      const open = current();
      if (open !== null || lines.length === before) lines.push(open ?? '');
      cur = null;
      return;
    }
    node.childNodes.forEach(walk);
  };
  root.childNodes.forEach(walk);
  const last = current();
  if (last !== null) lines.push(last);
  return lines.join('\n');
}

export function toPlainText(root: Element, ignore?: string): string {
  if (!ignore) return root.textContent.trim();
  const out: string[] = [];
  const walk = (node: Node): void => {
    if (node.nodeType === 3) out.push(node.nodeValue ?? '');
    else if (node.nodeType === 1 && !(node as Element).matches(ignore)) node.childNodes.forEach(walk);
  };
  root.childNodes.forEach(walk);
  return out.join('').trim();
}
