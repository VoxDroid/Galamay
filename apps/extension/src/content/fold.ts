/**
 * Collapses the text Galamay typed into the chat (the instruction block in
 * front of the user's first message, and `[galamay results]` messages), and
 * the AI's request blocks in its replies (a code block Galamay reads as tool
 * calls), into a one-line chip with the Galamay mark and a Show control. The
 * prose of a reply is never collapsed. Display only:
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
 *  - The user's own words always stay readable. For a first message the
 *    block goes alone where the site draws the message in separate line
 *    elements (the spec's `fold.lines`) and the block ends exactly at the end
 *    of one of them. Otherwise the whole message is hidden and Galamay shows
 *    the user's words after the chip, in its own element (`userWords`); Show
 *    brings back the site's message as it was drawn.
 *  - A request block is the site's whole code box (`fold.request`, header
 *    included), collapsed only once the reply holding it is finished, so
 *    nothing flickers while the site writes, and only when its code reads as
 *    calls (`parseRequest`): a block that does not is shown, for the user to
 *    see. A reply written again is shown whole until it is finished again.
 *
 * Runs after page changes the adapter's observer sees, at most every
 * `GAP_MS`, and puts back what the site's redraws took away; it gives up on
 * a message the site keeps redrawing (`REAPPLY_LIMIT`) and shows it whole.
 */
import tokens from '../generated/tokens.css?inline';
import foldCss from './fold.css?inline';
import { CHIP_GLYPHS } from '../generated/chip-glyphs.ts';
import { INSTRUCTIONS_END, INSTRUCTIONS_START, RESULTS_END, RESULTS_START } from '../shared/internal.ts';
import { toolWords } from '../shared/tool-words.ts';
import { language, tr, trKey, trMark, trn } from '../generated/i18n/tr.ts';
import type { ProviderSpec } from '../providers/spec.ts';
import { markImage, type MarkUrls } from './mark.ts';

/** On the site's message body: the whole body is Galamay's text. `closed` hides it. */
export const FOLD_ATTR = 'data-galamay-fold';
/** On each line element that holds the instruction block in front of the user's words. */
export const FOLD_LINE_ATTR = 'data-galamay-fold-line';
/** On the chip and on its parent, where the site lays the message out as a row. */
export const FOLD_ROW_ATTR = 'data-galamay-fold-row';
/** On the parent of a folded message of the user: a width the site pinned on it gives way to the chip. */
export const FOLD_BOX_ATTR = 'data-galamay-fold-box';
/** Galamay's own element in the message: the chip. */
export const FOLD_TAG = 'galamay-fold';

// A folded body keeps its width and gives up its height: a site that sizes the bubble from its text (seen on
// claude.ai, 2026-12-15, where a bubble with nothing in it shrank to its padding and squeezed the chip to nothing)
// then keeps the bubble as wide as the message was. A folded line inside a body that stays is taken out whole.
const PAGE_CSS =
  `[${FOLD_ATTR}="closed"]{display:block !important;height:0 !important;min-height:0 !important;max-height:0 !important;` +
  `overflow:hidden !important;visibility:hidden !important;margin-top:0 !important;margin-bottom:0 !important;` +
  `padding-top:0 !important;padding-bottom:0 !important;border-top-width:0 !important;border-bottom-width:0 !important;` +
  `pointer-events:none !important}` +
  `[${FOLD_LINE_ATTR}="closed"]{display:none !important}` +
  `[${FOLD_ROW_ATTR}]:not(${FOLD_TAG}){flex-wrap:wrap !important}` +
  // Grok measures the message's text and writes the width on the bubble (seen 2026-12-17: 64 px, only the mark and Show were left).
  `[${FOLD_BOX_ATTR}][style^="width:"],[${FOLD_BOX_ATTR}][style*="; width:"]{width:fit-content !important}`;

const GAP_MS = 200;
/** How many times per window a message's collapse is put back after the site took it away. */
const REAPPLY_LIMIT = 20;
const REAPPLY_WINDOW_MS = 10_000;
/** A message read as not Galamay's is read again while the site may still be filling it in. */
const SETTLE_MS = 5000;
/** Longest chip words that list every result; past it the results are counted by status. */
const LABEL_MAX = 60;

const SVG_NS = 'http://www.w3.org/2000/svg';
const STATUSES = ['ok', 'error', 'denied', 'blocked', 'skipped', 'running'] as const;
/** A result header line (protocol section 5); headers inside a body are escaped and never match. */
const HEADER = /^\[result id=(?:[A-Za-z0-9._-]{1,64}|-) tool=([A-Za-z0-9._-]{1,64}|-) status=(ok|error|denied|blocked|skipped|running)\]$/;

export function foldStyles(): string {
  return `${tokens.replace(/:root\b/g, '.chip')}\n${foldCss}`;
}

/** Text without any white space: sites draw line breaks and blank lines their own ways. */
function compact(s: string): string {
  return s.replace(/\s+/g, '');
}

const C_INSTRUCTIONS_START = compact(INSTRUCTIONS_START);
const C_INSTRUCTIONS_END = compact(INSTRUCTIONS_END);
/** The block's last line as a site may draw it: any white space between its words. */
const BLOCK_END = new RegExp(INSTRUCTIONS_END.replace(/[.*+?^${}()|[\]\\/]/g, '\\$&').replace(/ /g, '\\s+'));
const C_RESULTS_START = compact(RESULTS_START);
const C_RESULTS_END = compact(RESULTS_END);

const ESCAPED_START = /^\s*\\\[galamay (?:instructions|results)\\\]/;
const ESCAPE = /\\([!-/:-@[-`{-~])/g;

/**
 * The parts of a message as they were sent. Mistral (read live on
 * 2026-12-25) shows a chat's first message with markdown's escapes, as
 * `\[galamay instructions\]`. Only a message that starts so is read without
 * them: anywhere else a backslash is the user's own.
 */
export function unescaped(parts: readonly string[]): string[] {
  return ESCAPED_START.test(parts.join('')) ? parts.map((p) => p.replace(ESCAPE, '$1')) : [...parts];
}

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
 * What a message starts as, whatever follows: a results message, the
 * instruction block, or neither. For a message the site shows only the start
 * of: its end (and so `classify`) is not in the page.
 */
function startKind(text: string): 'results' | 'instructions' | null {
  const c = compact(text);
  if (c.startsWith(C_RESULTS_START)) return 'results';
  if (c.startsWith(C_INSTRUCTIONS_START)) return 'instructions';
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
  for (const [i, line] of lines.entries()) {
    acc += compact(line);
    if (acc !== '' && !acc.startsWith(C_INSTRUCTIONS_START) && !C_INSTRUCTIONS_START.startsWith(acc)) return -1;
    const at = acc.indexOf(C_INSTRUCTIONS_END);
    if (at < 0) continue;
    if (at + C_INSTRUCTIONS_END.length !== acc.length) return -1; // the line goes on past the block
    last = i;
    break;
  }
  if (last < 0) return -1;
  const written = lines.slice(last + 1).findIndex((line) => compact(line) !== '');
  return written < 0 ? lines.length - 1 : last + written;
}

/**
 * The user's own words after the instruction block, from the message's text
 * as read; null when there are none or the block's end is not found. For a
 * site that draws a message without line elements: the whole message is
 * hidden and these words are shown after the chip, in Galamay's own element.
 */
export function userWords(text: string): string | null {
  const m = BLOCK_END.exec(text);
  if (m === null) return null;
  const rest = text.slice(m.index + m[0].length).replace(/^\s*\n/, '').trimEnd();
  return rest.trim() === '' ? null : rest;
}

/** The states of a result in words, as the app's history says them: one, and counted. */
const STATUS_WORDS: Readonly<Record<(typeof STATUSES)[number], () => string>> = {
  ok: () => tr('done'),
  error: () => tr('failed'),
  denied: () => tr('denied'),
  blocked: () => tr('blocked'),
  skipped: () => tr('skipped'),
  running: () => tr('running'),
};
const STATUS_COUNTS: Readonly<Record<(typeof STATUSES)[number], (n: number) => string>> = {
  ok: (n) => trn(n, '{n} done', '{n} done'),
  error: (n) => trn(n, '{n} failed', '{n} failed'),
  denied: (n) => trn(n, '{n} denied', '{n} denied'),
  blocked: (n) => trn(n, '{n} blocked', '{n} blocked'),
  skipped: (n) => trn(n, '{n} skipped', '{n} skipped'),
  running: (n) => trn(n, '{n} running', '{n} running'),
};

/** A tool in words; a name nobody knows stays as it is (its characters were checked). */
const named = (tool: string): string => toolWords(tool) ?? tool;

/**
 * The chip's words for a results message, from its text with its line
 * breaks: one line per step, "Read a file: done", or counted by status when
 * the list is long ("6 done, 1 failed"). Without line breaks (a site that
 * draws lines its own way and nothing better known) the results cannot be told
 * apart safely, and the words are only "Galamay results".
 */
export function resultsLabel(text: string | null): string {
  if (text === null) return trKey(RESULTS_LABEL);
  const found: Array<{ tool: string; status: (typeof STATUSES)[number] }> = [];
  for (const raw of text.split('\n')) {
    const [, tool, status] = HEADER.exec(raw.replace(/\r$/, '')) ?? [];
    if (tool !== undefined && status !== undefined) found.push({ tool, status: status as (typeof STATUSES)[number] });
  }
  if (found.length === 0) return trKey(RESULTS_LABEL);
  const each = found.map((r) => (r.tool === '-' ? STATUS_WORDS[r.status]() : `${named(r.tool)}: ${STATUS_WORDS[r.status]()}`)).join(', ');
  if (each.length <= LABEL_MAX) return each;
  const counts = STATUSES.map((s) => [s, found.filter((r) => r.status === s).length] as const).filter(([, n]) => n > 0);
  return counts.map(([s, n]) => STATUS_COUNTS[s](n)).join(', ');
}

export const INSTRUCTIONS_LABEL = trMark('Galamay instructions');
export const RESULTS_LABEL = trMark('Galamay results');
export const REQUEST_LABEL = trMark('Galamay request');

/** The chip's words, never empty: when there are none, the plain name of what it stands for. */
export function chipWords(kind: 'results' | 'instructions' | 'request', words: string): string {
  if (words.trim() !== '') return words;
  return trKey(kind === 'results' ? RESULTS_LABEL : kind === 'instructions' ? INSTRUCTIONS_LABEL : REQUEST_LABEL);
}

/** Most calls in one request (protocol section 4). */
const MAX_CALLS = 50;
const TOOL_NAME = /^[A-Za-z0-9._-]{1,64}$/;

/**
 * The tool of each call in a code block, when the block is a request as
 * Galamay reads one: tagged `galamay`, or untagged (sites that lose the
 * tag), holding one JSON object whose `calls` are 1 to 50 objects, each with
 * a tool name, or the one-call shorthand `{"tool": ..., "args": ...}`
 * (protocol section 4: no longer taught, still read). Anything else (another
 * tag, JSON that does not parse, a call without a tool, an object with both
 * `calls` and `tool`) is null: such a block is shown, not collapsed. The app
 * decides what runs; this only says what the chip may stand for.
 */
export function parseRequest(code: string, language: string): string[] | null {
  const lang = language.trim().toLowerCase();
  if (lang !== 'galamay' && lang !== '') return null;
  let v: unknown;
  try {
    v = JSON.parse(code);
  } catch {
    return null;
  }
  if (typeof v !== 'object' || v === null || Array.isArray(v)) return null;
  const o = v as Record<string, unknown>;
  if ('tool' in o) {
    if ('calls' in o || typeof o['tool'] !== 'string' || !TOOL_NAME.test(o['tool'])) return null;
    return [o['tool']];
  }
  const calls = o['calls'];
  if (!Array.isArray(calls) || calls.length === 0 || calls.length > MAX_CALLS) return null;
  const tools: string[] = [];
  for (const c of calls as unknown[]) {
    if (typeof c !== 'object' || c === null || Array.isArray(c)) return null;
    const tool = (c as Record<string, unknown>)['tool'];
    if (typeof tool !== 'string' || !TOOL_NAME.test(tool)) return null;
    tools.push(tool);
  }
  return tools;
}

/** Most characters of the current item a to-do request's chip shows. */
const ITEM_CHARS = 80;

/** A to-do list the AI is writing, as its request chip says it. */
export interface TodoRequest {
  done: number;
  total: number;
  /** The item being done, in the AI's words, on one line; empty when none is. */
  current: string;
}

/**
 * The to-do list of a request that holds nothing but `todo.write` (the last
 * call's list), or null. The words are the AI's own, already on this page;
 * the shapes of other tools (`content`, `in_progress`, `completed`) are read
 * as the app reads them.
 */
export function todoRequest(code: string): TodoRequest | null {
  let v: unknown;
  try {
    v = JSON.parse(code);
  } catch {
    return null;
  }
  const obj = (x: unknown): Record<string, unknown> => (typeof x === 'object' && x !== null && !Array.isArray(x) ? (x as Record<string, unknown>) : {});
  const o = obj(v);
  const calls = Array.isArray(o['calls']) ? (o['calls'] as unknown[]).map(obj) : [o];
  if (calls.some((c) => c['tool'] !== 'todo.write')) return null;
  const items = obj(calls.at(-1)?.['args'])['items'];
  if (!Array.isArray(items) || items.length === 0) return null;
  let done = 0;
  let current = '';
  for (const raw of items as unknown[]) {
    const item = obj(raw);
    const status = item['status'];
    if (status === 'done' || status === 'completed') done++;
    else if (current === '' && (status === 'doing' || status === 'in_progress')) {
      const words = [item['text'], item['content'], item['title']].find((w) => typeof w === 'string') ?? '';
      // Shown on one line: what draws nothing or turns text around is left out.
      current = words.replace(/[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]+/gu, ' ').replace(/\s+/g, ' ').trim();
      if (current.length > ITEM_CHARS) current = `${Array.from(current).slice(0, ITEM_CHARS).join('')}\u2026`;
    }
  }
  return { done, total: items.length, current };
}

export function todoLabel(t: TodoRequest): string {
  const counts = tr('To-do list: {done} of {total}', { done: t.done, total: t.total });
  return t.current === '' ? counts : `${counts}, ${t.current}`;
}

/** The chip's words for a request: "Galamay request: List a folder", "Galamay request: 2 calls (Read a file, Write a file)", or only the count when that is long. */
export function requestLabel(tools: readonly string[]): string {
  const [first] = tools;
  if (tools.length === 1 && first !== undefined) {
    const one = tr('Galamay request: {tool}', { tool: named(first) });
    return one.length <= LABEL_MAX ? one : tr('Galamay request: 1 call');
  }
  const each = trn(tools.length, 'Galamay request: {n} call ({tools})', 'Galamay request: {n} calls ({tools})', { tools: tools.map(named).join(', ') });
  return each.length <= LABEL_MAX ? each : trn(tools.length, 'Galamay request: {n} call', 'Galamay request: {n} calls');
}

export interface FoldReaders {
  /** A message's text as the adapter reads it. */
  text(el: Element): string;
  /** The text of one line element. */
  line(el: Element): string;
  /** The exact code and language of one of the site's code boxes, as the adapter reads replies; null when it holds no code. */
  code?(box: Element): { code: string; language: string } | null;
  /** The reply is still being written (or written again): nothing in it is collapsed. */
  busy?(el: Element): boolean;
  /** Where the site's messages are looked for: the page shown now (the spec's `root`), else the document. */
  root?(): ParentNode;
  /** The site shows only the start of this message (its "show more" control is there). */
  cut?(el: Element): boolean;
  /**
   * `shown`, the text of a cut message, is Galamay's own: long enough to say
   * so and, when the text Galamay sent is known (`sent`), the start of it.
   * Without it (the page was loaded again) the length is all that is told.
   */
  cutOwn?(shown: string, sent: string | null): boolean;
}

export interface FoldOptions {
  /** The extension URLs of the mark; none in tests, which then show the waiting glyph in its place. */
  markUrls?: MarkUrls | undefined;
  /** Told a short line of fixed words and numbers when something is collapsed (for the adapter's trace); never any text of the page. */
  note?: ((text: string) => void) | undefined;
}

/** How a site's messages are folded (`fold` of its spec). */
type Folding = NonNullable<ProviderSpec['fold']>;

interface Folded {
  kind: 'results' | 'instructions' | 'request';
  el: Element;
  body: Element;
  /** The line elements that hold the block in front of the user's words; null: the whole body. */
  lines: Element[] | null;
  /** For a request: the code it was read from; a change is looked at again. */
  code?: string;
  open: boolean;
  placed: boolean;
  gaveUp: boolean;
  reapplied: number;
  windowStart: number;
  host: HTMLElement;
  chip: HTMLElement;
  word: HTMLElement;
  /** The chip's words in the language of the moment: asked again when the language changes. */
  words: () => string;
  button: HTMLButtonElement;
  /** The user's words shown after the chip while the whole message is hidden (a site without line elements). */
  rest: HTMLElement | null;
  /** Read as a message the site shows only the start of: looked at again when Galamay's record of what it sent comes. */
  cut: boolean;
}

interface Plain {
  kind: 'none';
  body: Element;
  /** What the message read as when it was left alone, and when. */
  cls: FoldClass;
  at: number;
  /** As in `Folded`. */
  cut: boolean;
}

/** A code box that is not a request (or holds no code yet): looked at again when its code changes. */
interface PlainBox {
  kind: 'none';
  code: string | null;
}

export class Fold {
  private readonly win: Window & typeof globalThis;
  private readonly doc: Document;
  private spec: ProviderSpec;
  private readonly readers: FoldReaders;
  private readonly states = new WeakMap<Element, Folded | Plain>();
  /** Per code box of a reply. */
  private readonly boxes = new WeakMap<Element, Folded | PlainBox>();
  private readonly markUrls: MarkUrls | undefined;
  private readonly traceNote: ((text: string) => void) | undefined;
  private readonly live = new Set<Folded>();
  /** The exact text Galamay typed for a message it saw sent. */
  private readonly sent = new WeakMap<Element, string>();
  private enabled = false;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private last = Number.NEGATIVE_INFINITY;
  private sheet: CSSStyleSheet | null = null;
  private styleEl: HTMLStyleElement | null = null;

  constructor(win: Window & typeof globalThis, spec: ProviderSpec, readers: FoldReaders, options: FoldOptions = {}) {
    this.win = win;
    this.doc = win.document;
    this.spec = spec;
    this.readers = readers;
    this.markUrls = options.markUrls;
    this.traceNote = options.note;
  }

  /** The page's design changed (see `variants` of the spec): messages are looked at with the new spec from now on. */
  setSpec(spec: ProviderSpec): void {
    if (spec === this.spec) return;
    this.spec = spec;
    if (this.enabled) this.schedule();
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
      this.forget(f);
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

  /**
   * The exact text Galamay typed for `el`, seen sent: the results chip lists
   * them from it, and the user's words after the chip of a cut first message
   * are taken from it (the page holds only the start of that message).
   */
  note(el: Element, text: string): void {
    this.sent.set(el, text);
    const st = this.states.get(el);
    if (st === undefined) return;
    if (st.cut) {
      // Read before this record was there: looked at again with it, at the next run.
      if (st.kind !== 'none') {
        this.unfold(st);
        this.live.delete(st);
      }
      this.states.delete(el);
      this.schedule();
      return;
    }
    if (st.kind === 'results') {
      st.words = () => resultsLabel(text);
      st.word.textContent = chipWords('results', st.words());
      this.label(st);
    }
  }

  /** Writes every chip's words again: the language changed. What is open stays open. */
  redraw(): void {
    for (const f of this.live) {
      f.word.textContent = chipWords(f.kind, f.words());
      f.chip.lang = language();
      this.label(f);
    }
  }

  dispose(): void {
    this.setEnabled(false);
  }

  /** Collapses what is new and puts back what the site took away. */
  run(): void {
    const fold = this.spec.fold;
    if (!this.enabled || !fold) return;
    this.last = performance.now();
    this.ensureSheet();
    let msgs: Element[];
    try {
      msgs = Array.from((this.readers.root?.() ?? this.doc).querySelectorAll(this.spec.userMessage));
    } catch {
      return;
    }
    for (const el of msgs) this.visit(el, fold);
    if (fold.request !== undefined) this.replies(fold.request);
    for (const f of this.live) {
      if (f.el.isConnected && f.body.isConnected) continue;
      // The site took the message or the code box away: Galamay's chip goes with it.
      this.unfold(f);
      this.live.delete(f);
      if (f.kind === 'request') this.boxes.delete(f.body);
    }
  }

  private forget(f: Folded): void {
    if (f.kind === 'request') this.boxes.delete(f.body);
    else this.states.delete(f.el);
  }

  /** The request blocks of finished replies. */
  private replies(boxSel: string): void {
    let replies: Element[];
    try {
      replies = Array.from((this.readers.root?.() ?? this.doc).querySelectorAll(this.spec.assistantMessage));
    } catch {
      return;
    }
    for (const el of replies) {
      if (this.readers.busy?.(el) === true) {
        // Written (again) now: shown as the site draws it until it is finished.
        for (const f of this.live) {
          if (f.kind === 'request' && f.el === el) {
            this.unfold(f);
            this.live.delete(f);
            this.boxes.delete(f.body);
          }
        }
        continue;
      }
      let boxes: Element[];
      try {
        boxes = Array.from(el.querySelectorAll(boxSel));
      } catch {
        return;
      }
      for (const box of boxes) this.visitBox(el, box);
    }
  }

  private visitBox(el: Element, box: Element): void {
    const read = this.readers.code?.(box) ?? null;
    const code = read?.code ?? null;
    const st = this.boxes.get(box);
    if (st !== undefined) {
      if (st.code === code) {
        if (st.kind === 'request') this.place(st);
        return;
      }
      if (st.kind === 'request') {
        this.unfold(st);
        this.live.delete(st);
      }
      this.boxes.delete(box);
    }
    const tools = read === null ? null : parseRequest(read.code, read.language);
    if (read === null || tools === null) {
      this.boxes.set(box, { kind: 'none', code });
      return;
    }
    this.traceNote?.(`fold request n=${tools.length}`);
    const todo = todoRequest(read.code);
    const f = this.make(el, box, 'request', null, () => (todo === null ? requestLabel(tools) : todoLabel(todo)));
    f.code = read.code;
    this.boxes.set(box, f);
    this.live.add(f);
    this.place(f);
  }

  private visit(el: Element, fold: Folding): void {
    const st = this.states.get(el);
    if (st !== undefined) {
      if (this.intact(el, st)) {
        if (st.kind !== 'none') this.place(st);
        else if (Date.now() - st.at < SETTLE_MS) this.recheck(el, st, fold);
        return;
      }
      // The site drew the message anew: look at it again.
      if (st.kind !== 'none') {
        this.unfold(st);
        this.live.delete(st);
      }
      this.states.delete(el);
    }
    this.look(el, fold);
  }

  private intact(el: Element, st: Folded | Plain): boolean {
    if (!st.body.isConnected || !el.contains(st.body)) return false;
    return st.kind === 'none' || st.lines === null || st.lines.every((l) => l.isConnected && st.body.contains(l));
  }

  /** A message left alone a moment ago is looked at again only when it reads as something else now. */
  private recheck(el: Element, st: Plain, fold: Folding): void {
    if (classify(this.readers.text(el)) === st.cls && (this.readers.cut?.(el) === true) === st.cut) return;
    this.states.delete(el);
    this.look(el, fold, st.at);
  }

  private look(el: Element, fold: Folding, since = Date.now()): void {
    const body = this.within(el, fold.body);
    if (body === null) return;
    const text = this.readers.text(el);
    if (text.trim() === '') return; // not filled in yet
    const sent = this.sent.get(el) ?? null;
    // The site keeps only the start of a long message and Galamay's own text is long: the start says
    // what the message is, and what Galamay knows it sent says the rest.
    const cutKind = this.readers.cut?.(el) === true && this.readers.cutOwn?.(text, sent) === true ? startKind(text) : null;
    if (cutKind !== null) {
      // The user's words are not in the page's text: they come from what was sent, or the chip stands alone.
      const rest = cutKind === 'instructions' && sent !== null ? userWords(sent) : null;
      const words = (): string => (cutKind === 'results' ? resultsLabel(sent) : trKey(INSTRUCTIONS_LABEL));
      this.traceNote?.(`fold user kind=${cutKind} cut=true`);
      const f = this.make(el, body, cutKind, null, words, rest, true);
      this.states.set(el, f);
      this.live.add(f);
      this.place(f);
      return;
    }
    const kind = classify(text);
    let lines: Element[] | null = null;
    let rest: string | null = null;
    if (kind === 'instructions_first') {
      lines = this.blockLines(body, text, fold);
      // No line elements that hold just the block: the whole message is hidden and the user's words shown by Galamay.
      if (lines === null) rest = userWords(text);
    }
    const cut = this.readers.cut?.(el) === true;
    if (kind === null || (kind === 'instructions_first' && lines === null && rest === null)) {
      // Noted only for a message the site shows part of that read as neither: that is where a fault would be.
      if (cut) this.traceNote?.('fold user kind=none cut=true');
      this.states.set(el, { kind: 'none', body, cls: kind, at: since, cut });
      return;
    }
    this.traceNote?.(`fold user kind=${kind === 'results' ? 'results' : 'instructions'} cut=${cut}`);
    const read = kind === 'results' ? (this.sent.get(el) ?? this.withBreaks(el)) : null;
    const words = (): string => (kind === 'results' ? resultsLabel(read) : trKey(INSTRUCTIONS_LABEL));
    const f = this.make(el, body, kind === 'results' ? 'results' : 'instructions', lines, words, rest, cut);
    this.states.set(el, f);
    this.live.add(f);
    this.place(f);
  }

  /** The line elements that hold the block, when the site draws the message in lines that all of its text is in. */
  private blockLines(body: Element, text: string, fold: Folding): Element[] | null {
    const sel = fold.lines;
    if (sel === undefined) return null;
    let lines: Element[];
    try {
      lines = Array.from(body.querySelectorAll(sel));
    } catch {
      return null;
    }
    const texts = unescaped(lines.map((l) => this.readers.line(l)));
    // Every word of the message is in one of the lines, so what is not hidden is all that is left.
    if (compact(texts.join('')) !== compact(text)) return null;
    const end = blockLineEnd(texts);
    return end < 0 ? null : lines.slice(0, end + 1);
  }

  private make(el: Element, body: Element, kind: Folded['kind'], lines: Element[] | null, words: () => string, restText: string | null = null, cut = false): Folded {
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
    chip.lang = language();
    chip.setAttribute('data-palette', 'waiting');
    const word = doc.createElement('span');
    word.className = 'word';
    word.textContent = chipWords(kind, words());
    const button = doc.createElement('button');
    button.type = 'button';
    button.className = 'toggle';
    chip.append(this.markUrls ? markImage(doc, this.markUrls) : this.glyph(), word, button);
    root.append(chip);
    const rest = restText === null ? null : this.restEl(body, restText);
    if (rest !== null) root.append(rest);
    const f: Folded = { kind, el, body, lines, open: false, placed: false, gaveUp: false, reapplied: 0, windowStart: 0, host, chip, word, words, button, rest, cut };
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

  /** In tests, where there is no extension to load the mark from: the waiting glyph in its box. */
  private glyph(): SVGSVGElement {
    const svg = this.doc.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('class', 'glyph');
    svg.setAttribute('width', '16');
    svg.setAttribute('height', '16');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('focusable', 'false');
    const path = this.doc.createElementNS(SVG_NS, 'path');
    path.setAttribute('fill', 'currentColor');
    path.setAttribute('d', CHIP_GLYPHS.waiting);
    svg.append(path);
    return svg;
  }

  /** The message's text with its line breaks, where the adapter's reading has them (not for lines drawn as `<br>`). */
  private withBreaks(el: Element): string | null {
    const t = this.readers.text(el);
    return t.includes('\n') ? t : null;
  }

  /** The user's words in the message's own look (the host resets every inherited style). */
  private restEl(body: Element, text: string): HTMLElement {
    const rest = this.doc.createElement('div');
    rest.className = 'rest';
    rest.textContent = text;
    try {
      const cs = this.win.getComputedStyle(body);
      for (const prop of ['color', 'font-family', 'font-size', 'font-weight', 'line-height', 'letter-spacing']) {
        const v = cs.getPropertyValue(prop);
        if (v !== '') rest.style.setProperty(prop, v);
      }
    } catch {
      // The defaults of the sheet stand.
    }
    return rest;
  }

  private label(f: Folded): void {
    if (f.rest !== null) f.rest.hidden = f.open;
    f.button.textContent = f.open ? tr('Hide') : tr('Show');
    f.button.setAttribute('aria-expanded', f.open ? 'true' : 'false');
    const words = f.word.textContent;
    f.button.setAttribute('aria-label', f.open ? tr('Hide {words}', { words }) : tr('Show {words}', { words }));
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
    this.ownRow(f.host);
    if (f.kind !== 'request') f.host.parentElement?.setAttribute(FOLD_BOX_ATTR, '');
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

  /**
   * A site may lay the message out as a row (seen on Gemini, 2026-12-15: the chip and the user's words sat on
   * one line). The chip then takes the whole row and the row is let wrap, so the words come under it.
   */
  private ownRow(host: HTMLElement): void {
    const parent = host.parentElement;
    const view = this.doc.defaultView;
    if (parent === null || view === null) return;
    const style = view.getComputedStyle(parent);
    const row = (style.display === 'flex' || style.display === 'inline-flex') && !style.flexDirection.startsWith('column');
    if (row === host.hasAttribute(FOLD_ROW_ATTR)) return;
    if (row) {
      host.setAttribute(FOLD_ROW_ATTR, '');
      parent.setAttribute(FOLD_ROW_ATTR, '');
    } else host.removeAttribute(FOLD_ROW_ATTR);
  }

  private unfold(f: Folded): void {
    if (f.lines === null) {
      if (f.body.hasAttribute(FOLD_ATTR)) f.body.removeAttribute(FOLD_ATTR);
    } else {
      for (const l of f.lines) if (l.hasAttribute(FOLD_LINE_ATTR)) l.removeAttribute(FOLD_LINE_ATTR);
    }
    f.host.parentElement?.removeAttribute(FOLD_BOX_ATTR);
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
