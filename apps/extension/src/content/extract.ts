/**
 * Reads a rendered reply back as markdown. Only the structure that matters to
 * the engine is rebuilt faithfully: fenced code blocks with their language
 * tag (tool calls live in a ```galamay block), paragraphs, line breaks, lists,
 * tables, headings and inline code. Everything is read through `textContent` and
 * element names; nothing from the page is ever parsed as HTML.
 */

import { agrees, askPageForCode } from '../shared/page-code.ts';
import type { CodeBlockRule, LanguageSource, ProviderSpec } from '../providers/spec.ts';

const BLOCKS = new Set([
  'P', 'DIV', 'SECTION', 'ARTICLE', 'HEADER', 'FOOTER', 'TABLE', 'THEAD', 'TBODY', 'TR', 'FIGURE', 'DETAILS', 'SUMMARY',
]);

/** A language tag as it may stand after a fence: a short word, lower case. Anything else is dropped. */
function cleanLanguage(raw: string): string {
  const t = raw.trim().toLowerCase();
  return /^[a-z0-9_+.#-]{1,40}$/.test(t) ? t : '';
}

function inside(block: Element, selector: string | undefined): Element | null {
  if (selector === undefined) return block;
  try {
    return block.matches(selector) ? block : block.querySelector(selector);
  } catch {
    return null;
  }
}

function stripRe(source: string | undefined): RegExp | null {
  if (source === undefined || source === '') return null;
  try {
    return new RegExp(source);
  } catch {
    return null;
  }
}

function languageFrom(block: Element, src: LanguageSource): string {
  if ('attr' in src) {
    const v = inside(block, src.selector)?.getAttribute(src.attr) ?? '';
    const re = stripRe(src.strip);
    return cleanLanguage(re ? v.replace(re, '') : v);
  }
  if ('classPrefix' in src) {
    const el = inside(block, src.selector);
    if (!el) return '';
    const re = stripRe(src.strip);
    for (const cls of Array.from(el.classList)) {
      if (!cls.startsWith(src.classPrefix)) continue;
      const v = cls.slice(src.classPrefix.length);
      return cleanLanguage(re ? v.replace(re, '') : v);
    }
    return '';
  }
  const el = inside(block, src.text);
  if (!el) return '';
  const re = stripRe(src.strip);
  const v = el.textContent;
  return cleanLanguage(re ? v.replace(re, '') : v);
}

// By the node's type number, which holds for a node of any window.
const isElement = (node: Node): node is Element => node.nodeType === 1;
const isText = (node: Node): node is Text => node.nodeType === 3;

/**
 * The code of an element that holds one element per line with no line break
 * between them (`CodeBlockRule.linePerElement`). Each element is a line, and
 * so is any text beside them that is more than line breaks, so nothing is
 * left out. A line break at the end of an element is not doubled.
 */
function elementLines(code: Element): string {
  const lines: string[] = [];
  for (const node of Array.from(code.childNodes)) {
    if (isElement(node)) lines.push(node.textContent.replace(/\r?\n$/, ''));
    else if (isText(node) && /[^\r\n]/.test(node.data)) lines.push(node.data);
  }
  return lines.join('\n');
}

/** The `top` of a line drawn by a code editor, from its inline style; lines without one keep their order. */
function lineTop(el: Element): number {
  const top = (el as HTMLElement).style.top;
  const n = Number.parseFloat(top);
  return Number.isFinite(n) ? n : Number.NaN;
}

function languageOf(block: Element, rule: CodeBlockRule): string {
  for (const src of rule.language ?? []) {
    const language = languageFrom(block, src);
    if (language !== '') return language;
  }
  return '';
}

/**
 * The code of one block. `unread`: a block of a site that draws finished
 * blocks again (`redrawn`) and no whole text of it is known; `code` is empty.
 */
export interface CodeRead {
  code: string;
  language: string;
  unread?: true;
}

/**
 * The last text read from the code element of a block that is drawn again
 * later (`CodeBlockRule.redrawn`). `whole`: read with the block no longer
 * written, or at the end of the reply. `owner`: the nearest id around the
 * block then, so an element the page uses again for another message does not
 * get this one's text.
 */
const kept = new WeakMap<Element, { code: string; language: string; whole: boolean; owner: string }>();

/** The texts of the elements under `el` that `selector` names. */
function textsOf(el: Element, selector: string): string[] {
  try {
    return [...el.querySelectorAll(selector)].map((x) => x.textContent);
  } catch {
    return [];
  }
}

/** A block with `redrawn`: its code element where the site still has it, else the whole text kept from it. Never its drawn lines. */
function readRedrawn(block: Element, rule: CodeBlockRule, redrawn: NonNullable<CodeBlockRule['redrawn']>): CodeRead {
  const language = languageOf(block, rule);
  const owner = block.closest('[id]')?.id ?? '';
  const was = kept.get(block);
  const before = was?.owner === owner ? was : undefined;
  const edited = inside(block, redrawn.editor) !== null;
  const sameLanguage = before === undefined || language === '' || before.language === '' || language === before.language;
  if (edited) {
    // A `code` element beside the editor has only the start of the code: it is not read.
    const drawn = redrawn.lines === undefined ? [] : textsOf(block, redrawn.lines);
    const code = redrawn.fromPage === true ? askPageForCode(block) : null;
    if (code !== null && agrees(code, drawn)) return { code, language };
    if (before?.whole === true && sameLanguage && agrees(before.code, drawn)) return { code: before.code, language: before.language || language };
    return { code: '', language, unread: true };
  }
  const el = inside(block, rule.code ?? 'code');
  if (el !== null) {
    let code = el.textContent;
    if (rule.trimTrailingNewline && code.endsWith('\n')) code = code.slice(0, -1);
    // An element emptied just before the editor takes its place does not replace what was read.
    if (code === '' && before !== undefined && before.code !== '') return { code: '', language, unread: true };
    // A text once whole stays whole when it is read again unchanged.
    const whole = inside(block, redrawn.writing) === null || (before?.whole === true && before.code === code);
    kept.set(block, { code, language, whole, owner });
    return { code, language };
  }
  if (before?.whole === true && sameLanguage) return { code: before.code, language: before.language || language };
  return { code: '', language, unread: true };
}

/**
 * At the end of a reply: the text of each block whose code element is still
 * there is whole, whether or not the block still says it is written.
 */
export function keepWholeCode(reply: Element, rule: CodeBlockRule | undefined): void {
  if (rule?.redrawn === undefined) return;
  let blocks: Element[];
  try {
    blocks = [...reply.querySelectorAll(rule.block)];
  } catch {
    return;
  }
  for (const block of blocks) {
    if (inside(block, rule.code ?? 'code') === null || inside(block, rule.redrawn.editor) !== null) continue;
    const read = readCodeBlock(block, rule);
    const entry = kept.get(block);
    if (entry !== undefined && read?.unread !== true) entry.whole = true;
  }
}

/** A block that can no longer be read: the editor stands there and no whole text was kept. */
export function codeLost(box: Element, rule: CodeBlockRule | undefined): boolean {
  if (rule?.redrawn === undefined || !matchesSafe(box, rule.block) || inside(box, rule.redrawn.editor) === null) return false;
  return readCodeBlock(box, rule)?.unread === true;
}

/**
 * The exact code and language of one code block drawn the way `rule` says.
 * Null when the block holds no code element, no code attribute and no lines.
 */
export function readCodeBlock(block: Element, rule: CodeBlockRule): CodeRead | null {
  if (rule.redrawn !== undefined) return readRedrawn(block, rule, rule.redrawn);
  let code: string | null = null;
  if (rule.codeAttr) {
    const v = inside(block, rule.codeAttr.selector)?.getAttribute(rule.codeAttr.name);
    if (v !== null && v !== undefined) code = v;
  }
  if (code === null) {
    const text = (el: Element): string => (rule.linePerElement === true ? elementLines(el) : el.textContent);
    const sels = rule.code !== undefined ? [rule.code] : ['pre > code', 'pre', 'code'];
    for (const sel of sels) {
      const el = inside(block, sel);
      if (el && el !== block) {
        code = text(el);
        break;
      }
      if (el === block && rule.code !== undefined) {
        code = text(el);
        break;
      }
    }
  }
  if (code === null && rule.lines !== undefined) {
    let lines: Element[];
    try {
      lines = Array.from(block.querySelectorAll(rule.lines));
    } catch {
      lines = [];
    }
    if (lines.length > 0) {
      const ordered = lines
        .map((el, i) => ({ el, i, top: lineTop(el) }))
        .sort((a, b) => (Number.isNaN(a.top) || Number.isNaN(b.top) ? a.i - b.i : a.top - b.top || a.i - b.i));
      code = ordered.map((l) => l.el.textContent.replace(/\u00a0/g, ' ')).join('\n');
    }
  }
  if (code === null) return null;
  if (rule.trimTrailingNewline && code.endsWith('\n')) code = code.slice(0, -1);
  return { code, language: languageOf(block, rule) };
}

/**
 * The code and language of one code box of a reply, read the way a reply is
 * read: by the spec's code block rule where the box is one of its blocks,
 * else as a plain `pre` (the box itself or the first inside it). Null for a
 * block whose code cannot be read (see `CodeRead.unread`).
 */
export function readCodeBox(box: Element, rule?: CodeBlockRule): { code: string; language: string } | null {
  if (rule && matchesSafe(box, rule.block)) {
    const read = readCodeBlock(box, rule);
    // Such a box is not read as a plain `pre` either: it holds the editor's drawn lines.
    if (read !== null) return read.unread === true ? null : read;
  }
  const pre = box.tagName.toUpperCase() === 'PRE' ? box : box.querySelector('pre');
  if (pre === null) return null;
  return { code: (pre.querySelector('code') ?? pre).textContent, language: codeLanguage(pre) };
}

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

function matchesSafe(el: Element, sel: string | undefined): boolean {
  if (sel === undefined || sel === '') return false;
  try {
    return el.matches(sel);
  } catch {
    return false;
  }
}

/**
 * The list items of `list`: its `li` children, also where the site wraps
 * each item in an element of its own (AI Studio draws `ul > ms-cmark-node >
 * li`). Items of nested lists are not included.
 */
function listItems(list: Element, ignore: string | undefined): Element[] {
  const items: Element[] = [];
  const visit = (el: Element): void => {
    for (const child of Array.from(el.children)) {
      const tag = child.tagName.toUpperCase();
      if (tag === 'LI') items.push(child);
      else if (tag !== 'UL' && tag !== 'OL' && !matchesSafe(child, ignore)) visit(child);
    }
  };
  visit(list);
  return items;
}

/**
 * The rows of a table that is read as one, each a list of its cells; null for
 * one read as plain blocks: a table with a code block (its fence needs lines
 * of its own), with a table inside, or with a single column.
 */
function tableRows(table: Element, codeBlock: string | undefined, ignore: string | undefined): Element[][] | null {
  if (table.querySelector('pre, table') !== null) return null;
  try {
    if (codeBlock !== undefined && codeBlock !== '' && table.querySelector(codeBlock) !== null) return null;
  } catch {
    return null;
  }
  const rows = Array.from(table.querySelectorAll('tr'))
    .map((tr) => Array.from(tr.children).filter((c) => /^t[dh]$/i.test(c.tagName) && !matchesSafe(c, ignore)))
    .filter((cells) => cells.length > 0);
  return rows.some((cells) => cells.length > 1) ? rows : null;
}

function inlineCodeText(t: string): string {
  const f = t.includes('`') ? '``' : '`';
  return `${f}${t}${f}`;
}

/**
 * `inlineCode`: elements the site draws inline code with when it does not
 * use `code` (AI Studio: `span.inline-code`); read as text in backticks.
 * `onUnread` is called for a code block whose code cannot be read; an empty
 * fence stands in its place.
 */
export function toMarkdown(root: Element, ignore?: string, codeRule?: CodeBlockRule, inlineCode?: string, onUnread?: () => void): string {
  let out: string[] = [];
  const blocks: string[] = [];
  /** The ones of them that are quotes with code in them. */
  const quotes = new Set<number>();

  /** The markdown of `el`'s children on their own, sharing the code block placeholders. */
  const inner = (el: Element, listDepth: number): string => {
    const saved = out;
    out = [];
    el.childNodes.forEach((c) => {
      walk(c, listDepth);
    });
    const text = out.join('');
    out = saved;
    return text;
  };

  const pushBlock = (code: string, language: string): void => {
    const body = code.endsWith('\n') ? code : `${code}\n`;
    const f = fence(body);
    blocks.push(`${f}${language}\n${body}${f}`);
    out.push(`\n\n\uE000${blocks.length - 1}\uE000\n\n`);
  };

  // The last thing written was a <br>: a line break character right after it draws nothing.
  let afterBr = false;
  const walk = (node: Node, listDepth: number): void => {
    if (isText(node)) {
      // U+E000 marks code block placeholders below; it is removed from page text.
      let text = node.data.replace(/\uE000/g, '');
      if (afterBr) text = text.replace(/^\r?\n/, '');
      if (text !== '') afterBr = false;
      out.push(text);
      return;
    }
    afterBr = false;
    if (node.nodeType !== 1) return;
    const el = node as Element;
    if (matchesSafe(el, ignore)) return;
    if (inlineCode && matchesSafe(el, inlineCode)) {
      out.push(inlineCodeText(el.textContent.replace(/\uE000/g, '')));
      return;
    }
    if (codeRule && matchesSafe(el, codeRule.block)) {
      const read = readCodeBlock(el, codeRule);
      if (read !== null) {
        if (read.unread === true) onUnread?.();
        pushBlock(read.code, read.language);
        return;
      }
    }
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
        afterBr = true;
        return;
      case 'PRE':
        pushBlock((el.querySelector('code') ?? el).textContent, codeLanguage(el));
        return;
      case 'CODE':
        out.push(inlineCodeText(el.textContent.replace(/\uE000/g, '')));
        return;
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
        for (const item of listItems(el, ignore)) {
          // The paragraphs of an item (`li > p`) do not open a blank line after its marker.
          const text = inner(item, listDepth + 1)
            .replace(/[ \t]+\n/g, '\n')
            .replace(/\n{3,}/g, '\n\n')
            .trim();
          // A code box that comes first starts on a line of its own: a fence behind the marker is none for the app.
          const box = /^\uE000(\d+)\uE000/.exec(text);
          const gap = box !== null && !quotes.has(Number(box[1])) ? '\n' : ' ';
          out.push(`\n${'  '.repeat(listDepth)}${tag === 'OL' ? `${n++}.` : '-'}${gap}${text}`);
        }
        out.push('\n\n');
        return;
      }
      case 'BLOCKQUOTE': {
        const quoted = toMarkdown(el, ignore, codeRule, inlineCode, onUnread)
          .split('\n')
          .map((l) => (l === '' ? '>' : `> ${l}`))
          .join('\n');
        if (quoted.includes('```')) {
          // Its code is as it stands on the page: the clean-up below does not touch it.
          quotes.add(blocks.push(quoted) - 1);
          out.push(`\n\n\uE000${blocks.length - 1}\uE000\n\n`);
        } else out.push(`\n\n${quoted}\n\n`);
        return;
      }
      case 'TABLE': {
        const rows = tableRows(el, codeRule?.block, ignore);
        if (rows === null) break;
        const lines = rows.map((cells) => cells.map((c) => inner(c, listDepth).replace(/\s+/g, ' ').trim().replace(/\|/g, '\\|')));
        const width = Math.max(...lines.map((l) => l.length));
        const drawn = lines.map((l) => `| ${[...l, ...Array<string>(width - l.length).fill('')].join(' | ')} |`);
        drawn.splice(1, 0, `| ${Array<string>(width).fill('---').join(' | ')} |`);
        const caption = Array.from(el.children).find((c) => c.tagName.toUpperCase() === 'CAPTION');
        if (caption !== undefined) out.push(`\n\n${inner(caption, listDepth).trim()}`);
        out.push(`\n\n${drawn.join('\n')}\n\n`);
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
    }
    const block = BLOCKS.has(tag);
    if (block) out.push('\n\n');
    el.childNodes.forEach((c) => walk(c, listDepth));
    if (block) out.push('\n\n');
  };

  root.childNodes.forEach((c) => walk(c, 0));
  return out
    .join('')
    .replace(/\r\n/g, '\n')
    .replace(/[ \t]+\n/g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim()
    // Every other part is the number of a code block; the block goes back in its place.
    .split(/\uE000(\d+)\uE000/)
    .map((part, i) => (i % 2 === 0 ? part : blocks[Number(part)]))
    .join('');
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
    if (isText(node)) {
      cur = (cur ?? '') + node.data;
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

/**
 * The text of a reply as the spec says to read it. Where the spec names a
 * content element, only that element is read (the final one, else the one
 * written into while streaming); a reply without it has no text yet.
 * `onUnread`: see `toMarkdown`.
 */
export function readReply(
  el: Element,
  spec: Pick<ProviderSpec, 'assistantContent' | 'assistantContentAll' | 'streamingContent' | 'extract' | 'replyIgnore' | 'codeBlock' | 'inlineCode'>,
  onUnread?: () => void,
): string {
  const find = (sel: string | undefined): Element | null => {
    if (sel === undefined || sel === '') return null;
    try {
      return el.matches(sel) ? el : el.querySelector(sel);
    } catch {
      return null;
    }
  };
  const read = (content: Element): string =>
    spec.extract === 'markdown'
      ? toMarkdown(content, spec.replyIgnore, spec.codeBlock, spec.inlineCode, onUnread)
      : toPlainText(content, spec.replyIgnore);
  // Where the spec says so, a reply is drawn as several content elements side by side (the words in one, a code box in the next): all are read, in page order.
  const parts = spec.assistantContentAll === true ? several(el, spec.assistantContent) : [];
  if (parts.length > 1) return parts.map(read).filter((text) => text !== '').join('\n\n');
  let content: Element | null = el;
  if (spec.assistantContent || spec.streamingContent) content = find(spec.assistantContent) ?? find(spec.streamingContent);
  if (content === null) return '';
  return read(content);
}

/** The elements under `el` that match `sel` and are not inside another match. */
function several(el: Element, sel: string | undefined): Element[] {
  if (sel === undefined || sel === '') return [];
  try {
    if (el.matches(sel)) return [];
    const all = [...el.querySelectorAll(sel)];
    return all.filter((one) => !all.some((other) => other !== one && other.contains(one)));
  } catch {
    return [];
  }
}

/** The first line with anything on it in `el`: of its first text that is not blank. */
export function firstTextLine(el: Element): string {
  for (const node of Array.from(el.childNodes)) {
    let line = '';
    if (isElement(node)) line = firstTextLine(node);
    else if (isText(node)) line = node.data.split('\n').map((l) => l.trim()).find((l) => l !== '') ?? '';
    if (line !== '') return line;
  }
  return '';
}

export function toPlainText(root: Element, ignore?: string): string {
  if (!ignore) return root.textContent.trim();
  const out: string[] = [];
  const walk = (node: Node): void => {
    if (isText(node)) out.push(node.data);
    else if (isElement(node) && !matchesSafe(node, ignore)) node.childNodes.forEach(walk);
  };
  root.childNodes.forEach(walk);
  return out.join('').trim();
}
