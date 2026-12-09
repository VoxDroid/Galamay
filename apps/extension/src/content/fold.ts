/**
 * Collapses the text Galamay typed into the chat (the instruction block in
 * front of the user's first message, and `[galamay results]` messages) into
 * a one-line chip with a Show control. Display only:
 *
 *  - What was typed and sent is unchanged; Show reveals exactly what the site
 *    drew, Hide collapses it again.
 *  - The site's elements are never moved, wrapped or removed, and no HTML is
 *    written. A data attribute on the site's message body (or on the lines
 *    that hold the block) and one page style rule hide them; the chip is an
 *    element of Galamay's own put just before the body, with a closed shadow
 *    root and no text of its own in the page, so reading a message gives the
 *    same text collapsed or not.
 *  - Nothing else depends on it: the adapter reads, recognises and reports
 *    messages exactly as before, and the attribute is not one the adapter's
 *    observer watches, so setting it starts nothing.
 *  - The user's own words are never hidden. For a first message the block
 *    goes alone only where the site draws the message in separate line
 *    elements (the spec's `fold.lines`) and the block ends exactly at the end
 *    of one of them; otherwise that message is left as it is.
 *
 * Runs after page changes the adapter's observer sees, at most every
 * `GAP_MS`, and puts back what the site's redraws took away; it gives up on
 * a message the site keeps redrawing (`REAPPLY_LIMIT`) and shows it whole.
 */
import tokens from '../generated/tokens.css?inline';
import foldCss from './fold.css?inline';
import { CHIP_GLYPHS } from '../generated/chip-glyphs.ts';
import { INSTRUCTIONS_END, INSTRUCTIONS_START, RESULTS_END, RESULTS_START } from '../shared/internal.ts';
import type { ProviderSpec } from '../providers/spec.ts';

/** On the site's message body: the whole body is Galamay's text. `closed` hides it. */
export const FOLD_ATTR = 'data-galamay-fold';
/** On each line element that holds the instruction block in front of the user's words. */
export const FOLD_LINE_ATTR = 'data-galamay-fold-line';
/** Galamay's own element in the message: the chip. */
export const FOLD_TAG = 'galamay-fold';

const PAGE_CSS = `[${FOLD_ATTR}="closed"],[${FOLD_LINE_ATTR}="closed"]{display:none !important}`;

const GAP_MS = 200;
/** How many times per window a message's collapse is put back after the site took it away. */
const REAPPLY_LIMIT = 20;
const REAPPLY_WINDOW_MS = 10_000;
/** A message read as not Galamay's is read again while the site may still be filling it in. */
const SETTLE_MS = 5000;
/** Longest chip words that list every result; past it the results are counted by status. */
const LABEL_MAX = 60;

const SVG_NS = 'http://www.w3.org/2000/svg';
const STATUSES = ['ok', 'error', 'denied', 'blocked', 'skipped'] as const;
/** A result header line (protocol section 5); headers inside a body are escaped and never match. */
const HEADER = /^\[result id=(?:[A-Za-z0-9._-]{1,64}|-) tool=([A-Za-z0-9._-]{1,64}|-) status=(ok|error|denied|blocked|skipped)\]$/;

export function foldStyles(): string {
  return `${tokens.replace(/:root\b/g, '.chip')}\n${foldCss}`;
}

/** Text without any white space: sites draw line breaks and blank lines their own ways. */
function compact(s: string): string {
  return s.replace(/\s+/g, '');
}

const C_INSTRUCTIONS_START = compact(INSTRUCTIONS_START);
const C_INSTRUCTIONS_END = compact(INSTRUCTIONS_END);
const C_RESULTS_START = compact(RESULTS_START);
const C_RESULTS_END = compact(RESULTS_END);

export type FoldClass = 'results' | 'instructions' | 'instructions_first' | null;

/**
 * What a message is, from its text as read: a results message (it starts
 * with `[galamay results]` and its only `[/galamay results]` ends it), the
 * instruction block alone, the block followed by more (the user's words), or
 * none of these.
 */
export function classify(text: string): FoldClass {
  const c = compact(text);
  if (c.startsWith(C_RESULTS_START)) {
    const end = c.indexOf(C_RESULTS_END);
    return end >= 0 && end === c.length - C_RESULTS_END.length ? 'results' : null;
  }
  if (c.startsWith(C_INSTRUCTIONS_START)) {
    const end = c.indexOf(C_INSTRUCTIONS_END);
    if (end < 0) return null;
    return end === c.length - C_INSTRUCTIONS_END.length ? 'instructions' : 'instructions_first';
  }
  return null;
}

/**
 * Which of a message's lines hold the instruction block: the index of the
 * last of them (blank lines right after it included), or -1. The block must
 * start the first line and end exactly at the end of a line, so no line
 * that is hidden holds anything of the user's.
 */
export function blockLineEnd(lines: readonly string[]): number {
  let acc = '';
  let last = -1;
  for (let i = 0; i < lines.length; i++) {
    acc += compact(lines[i] ?? '');
    if (acc !== '' && !acc.startsWith(C_INSTRUCTIONS_START) && !C_INSTRUCTIONS_START.startsWith(acc)) return -1;
    const at = acc.indexOf(C_INSTRUCTIONS_END);
    if (at < 0) continue;
    if (at + C_INSTRUCTIONS_END.length !== acc.length) return -1; // the line goes on past the block
    last = i;
    break;
  }
  if (last < 0) return -1;
  while (last + 1 < lines.length && compact(lines[last + 1] ?? '') === '') last++;
  return last;
}

/**
 * The chip's words for a results message, from its text with its line
 * breaks: "Galamay: 1 result, fs.read ok", or counted by status when the
 * list is long. Without line breaks (a site that draws lines its own way and
 * nothing better known) the results cannot be told apart safely, and the
 * words are only "Galamay results".
 */
export function resultsLabel(text: string | null): string {
  if (text === null) return 'Galamay results';
  const found: Array<{ tool: string; status: (typeof STATUSES)[number] }> = [];
  for (const raw of text.split('\n')) {
    const m = HEADER.exec(raw.replace(/\r$/, ''));
    if (m) found.push({ tool: m[1] ?? '-', status: (m[2] ?? 'error') as (typeof STATUSES)[number] });
  }
  if (found.length === 0) return 'Galamay results';
  const head = `Galamay: ${found.length} ${found.length === 1 ? 'result' : 'results'}`;
  const each = `${head}, ${found.map((r) => (r.tool === '-' ? r.status : `${r.tool} ${r.status}`)).join(', ')}`;
  if (each.length <= LABEL_MAX) return each;
  const counts = STATUSES.map((s) => [s, found.filter((r) => r.status === s).length] as const).filter(([, n]) => n > 0);
  return `${head}, ${counts.map(([s, n]) => `${n} ${s}`).join(', ')}`;
}

export const INSTRUCTIONS_LABEL = 'Galamay instructions';

export interface FoldReaders {
  /** A message's text as the adapter reads it. */
  text(el: Element): string;
  /** The text of one line element. */
  line(el: Element): string;
}

interface Folded {
  kind: 'results' | 'instructions';
  el: Element;
  body: Element;
  /** The line elements that hold the block in front of the user's words; null: the whole body. */
  lines: Element[] | null;
  open: boolean;
  placed: boolean;
  gaveUp: boolean;
  reapplied: number;
  windowStart: number;
  host: HTMLElement;
  word: HTMLElement;
  button: HTMLButtonElement;
}

interface Plain {
  kind: 'none';
  body: Element;
  /** What the message read as when it was left alone, and when. */
  cls: FoldClass;
  at: number;
}

export class Fold {
  private readonly win: Window & typeof globalThis;
  private readonly doc: Document;
  private readonly spec: ProviderSpec;
  private readonly readers: FoldReaders;
  private readonly states = new WeakMap<Element, Folded | Plain>();
  private readonly live = new Set<Folded>();
  /** The exact text Galamay typed for a message it saw sent. */
  private readonly sent = new WeakMap<Element, string>();
  private enabled = false;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private last = Number.NEGATIVE_INFINITY;
  private sheet: CSSStyleSheet | null = null;
  private styleEl: HTMLStyleElement | null = null;

  constructor(win: Window & typeof globalThis, spec: ProviderSpec, readers: FoldReaders) {
    this.win = win;
    this.doc = win.document;
    this.spec = spec;
    this.readers = readers;
  }

  /** Collapsing on (Galamay on, and the setting on) or off: off shows every message whole at once. */
  setEnabled(on: boolean): void {
    if (on === this.enabled) return;
    this.enabled = on;
    if (on) {
      this.run();
      return;
    }
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
    for (const f of this.live) {
      this.unfold(f);
      this.states.delete(f.el);
    }
    this.live.clear();
    this.removeSheet();
  }

  get active(): boolean {
    return this.enabled;
  }

  /** After a page change: runs soon, at most every `GAP_MS`. */
  schedule(): void {
    if (!this.enabled || this.timer !== null) return;
    this.timer = setTimeout(
      () => {
        this.timer = null;
        this.run();
      },
      Math.max(0, this.last + GAP_MS - performance.now()),
    );
  }

  /** The exact text Galamay typed for `el`, seen sent: the results chip lists them from it. */
  note(el: Element, text: string): void {
    this.sent.set(el, text);
    const st = this.states.get(el);
    if (st !== undefined && st.kind === 'results') {
      st.word.textContent = resultsLabel(text);
      this.label(st);
    }
  }

  dispose(): void {
    this.setEnabled(false);
  }

  /** Collapses what is new and puts back what the site took away. */
  run(): void {
    if (!this.enabled || !this.spec.fold) return;
    this.last = performance.now();
    this.ensureSheet();
    let msgs: Element[];
    try {
      msgs = Array.from(this.doc.querySelectorAll(this.spec.userMessage));
    } catch {
      return;
    }
    for (const el of msgs) this.visit(el);
    for (const f of this.live) if (!f.el.isConnected) this.live.delete(f);
  }

  private visit(el: Element): void {
    const st = this.states.get(el);
    if (st !== undefined) {
      if (this.intact(el, st)) {
        if (st.kind !== 'none') this.place(st);
        else if (Date.now() - st.at < SETTLE_MS) this.recheck(el, st);
        return;
      }
      // The site drew the message anew: look at it again.
      if (st.kind !== 'none') {
        this.unfold(st);
        this.live.delete(st);
      }
      this.states.delete(el);
    }
    this.look(el);
  }

  private intact(el: Element, st: Folded | Plain): boolean {
    if (!st.body.isConnected || !el.contains(st.body)) return false;
    return st.kind === 'none' || st.lines === null || st.lines.every((l) => l.isConnected && st.body.contains(l));
  }

  /** A message left alone a moment ago is looked at again only when it reads as something else now. */
  private recheck(el: Element, st: Plain): void {
    if (classify(this.readers.text(el)) === st.cls) return;
    this.states.delete(el);
    this.look(el, st.at);
  }

  private look(el: Element, since = Date.now()): void {
    const fold = this.spec.fold;
    if (!fold) return;
    const body = this.within(el, fold.body);
    if (body === null) return;
    const text = this.readers.text(el);
    if (text.trim() === '') return; // not filled in yet
    const kind = classify(text);
    let lines: Element[] | null = null;
    if (kind === 'instructions_first') lines = this.blockLines(body, text);
    if (kind === null || (kind === 'instructions_first' && lines === null)) {
      this.states.set(el, { kind: 'none', body, cls: kind, at: since });
      return;
    }
    const f = this.make(el, body, kind === 'results' ? 'results' : 'instructions', lines);
    this.states.set(el, f);
    this.live.add(f);
    this.place(f);
  }

  /** The line elements that hold the block, when the site draws the message in lines that all of its text is in. */
  private blockLines(body: Element, text: string): Element[] | null {
    const sel = this.spec.fold?.lines;
    if (sel === undefined) return null;
    let lines: Element[];
    try {
      lines = Array.from(body.querySelectorAll(sel));
    } catch {
      return null;
    }
    const texts = lines.map((l) => this.readers.line(l));
    // Every word of the message is in one of the lines, so what is not hidden is all that is left.
    if (compact(texts.join('')) !== compact(text)) return null;
    const end = blockLineEnd(texts);
    return end < 0 ? null : lines.slice(0, end + 1);
  }

  private make(el: Element, body: Element, kind: 'results' | 'instructions', lines: Element[] | null): Folded {
    const doc = this.doc;
    const host = doc.createElement(FOLD_TAG);
    const root = host.attachShadow({ mode: 'closed' });
    try {
      // A constructed sheet is not subject to the page's style-src policy.
      const sheet = new this.win.CSSStyleSheet();
      sheet.replaceSync(foldStyles());
      root.adoptedStyleSheets = [sheet];
    } catch {
      const style = doc.createElement('style');
      style.textContent = foldStyles();
      root.append(style);
    }
    const chip = doc.createElement('span');
    chip.className = 'chip';
    chip.setAttribute('data-palette', 'waiting');
    const svg = doc.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('class', 'glyph');
    svg.setAttribute('width', '16');
    svg.setAttribute('height', '16');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('focusable', 'false');
    const path = doc.createElementNS(SVG_NS, 'path');
    path.setAttribute('fill', 'currentColor');
    path.setAttribute('d', CHIP_GLYPHS.waiting);
    svg.append(path);
    const word = doc.createElement('span');
    word.className = 'word';
    word.textContent = kind === 'results' ? resultsLabel(this.sent.get(el) ?? this.withBreaks(el)) : INSTRUCTIONS_LABEL;
    const button = doc.createElement('button');
    button.type = 'button';
    button.className = 'toggle';
    chip.append(svg, word, button);
    root.append(chip);
    const f: Folded = { kind, el, body, lines, open: false, placed: false, gaveUp: false, reapplied: 0, windowStart: 0, host, word, button };
    this.label(f);
    button.addEventListener('click', (e) => {
      e.preventDefault();
      f.open = !f.open;
      this.label(f);
      this.place(f, true);
    });
    // The chip is Galamay's: the site's own handlers on the message (edit on click, keyboard shortcuts) do not see it.
    for (const type of ['click', 'dblclick', 'mousedown', 'mouseup', 'pointerdown', 'pointerup', 'keydown', 'keyup', 'keypress']) {
      chip.addEventListener(type, (e) => e.stopPropagation());
    }
    return f;
  }

  /** The message's text with its line breaks, where the adapter's reading has them (not for lines drawn as `<br>`). */
  private withBreaks(el: Element): string | null {
    const t = this.readers.text(el);
    return t.includes('\n') ? t : null;
  }

  private label(f: Folded): void {
    f.button.textContent = f.open ? 'Hide' : 'Show';
    f.button.setAttribute('aria-expanded', f.open ? 'true' : 'false');
    f.button.setAttribute('aria-label', `${f.open ? 'Hide' : 'Show'} ${f.word.textContent}`);
  }

  /** Puts the attribute and the chip where they belong; counts it when the site had taken them away. */
  private place(f: Folded, byUser = false): void {
    if (f.gaveUp) return;
    const want = f.open ? 'open' : 'closed';
    let changed = false;
    if (f.lines === null) {
      if (f.body.getAttribute(FOLD_ATTR) !== want) {
        f.body.setAttribute(FOLD_ATTR, want);
        changed = true;
      }
    } else {
      for (const l of f.lines) {
        if (l.getAttribute(FOLD_LINE_ATTR) !== want) {
          l.setAttribute(FOLD_LINE_ATTR, want);
          changed = true;
        }
      }
    }
    if (f.host.parentNode !== f.body.parentNode || f.host.nextElementSibling !== f.body) {
      f.body.before(f.host);
      changed = true;
    }
    if (!changed || byUser) {
      f.placed = true;
      return;
    }
    if (!f.placed) {
      f.placed = true;
      return;
    }
    const now = Date.now();
    if (now - f.windowStart > REAPPLY_WINDOW_MS) {
      f.windowStart = now;
      f.reapplied = 0;
    }
    if (++f.reapplied > REAPPLY_LIMIT) {
      // The site keeps drawing it again: it is shown whole, as the site draws it.
      this.unfold(f);
      f.gaveUp = true;
    }
  }

  private unfold(f: Folded): void {
    if (f.lines === null) {
      if (f.body.hasAttribute(FOLD_ATTR)) f.body.removeAttribute(FOLD_ATTR);
    } else {
      for (const l of f.lines) if (l.hasAttribute(FOLD_LINE_ATTR)) l.removeAttribute(FOLD_LINE_ATTR);
    }
    f.host.remove();
  }

  private ensureSheet(): void {
    const doc = this.doc;
    if (this.sheet !== null) {
      if (!doc.adoptedStyleSheets.includes(this.sheet)) doc.adoptedStyleSheets = [...doc.adoptedStyleSheets, this.sheet];
      return;
    }
    if (this.styleEl !== null) {
      if (!this.styleEl.isConnected) doc.documentElement.append(this.styleEl);
      return;
    }
    try {
      // A constructed sheet is not subject to the page's style-src policy and adds no element to the page.
      const sheet = new this.win.CSSStyleSheet();
      sheet.replaceSync(PAGE_CSS);
      doc.adoptedStyleSheets = [...doc.adoptedStyleSheets, sheet];
      this.sheet = sheet;
    } catch {
      const style = doc.createElement('style');
      style.textContent = PAGE_CSS;
      doc.documentElement.append(style);
      this.styleEl = style;
    }
  }

  private removeSheet(): void {
    const sheet = this.sheet;
    if (sheet !== null) {
      try {
        this.doc.adoptedStyleSheets = this.doc.adoptedStyleSheets.filter((s) => s !== sheet);
      } catch {
        // The rule matches nothing once no message carries the attribute.
      }
    }
    this.styleEl?.remove();
    this.sheet = null;
    this.styleEl = null;
  }

  private within(root: Element, sel: string): Element | null {
    try {
      return root.matches(sel) ? root : root.querySelector(sel);
    } catch {
      return null;
    }
  }
}
