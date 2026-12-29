// How the AI's task list is drawn: which items stand on their own line, which
// are folded away, and how far the arm beside them has reached.
import type { TodoItem } from './types.ts';

/** Most finished items at the start of a list that keep a line each; more are folded into one. */
export const DONE_SHOWN = 3;
/** Most lines from the item being done on; the rest are folded. */
export const AHEAD_SHOWN = 6;

export type TodoMark = 'done' | 'doing' | 'todo';

export interface TodoRow {
  /** The item's place in the list, or -1 for the line that stands for folded finished items. */
  at: number;
  text: string;
  mark: TodoMark;
  /** Where the arm is on this line: it passes through, ends here, or has not come this far. */
  arm: 'through' | 'tip' | 'ahead';
}

export interface TodoPicture {
  done: number;
  total: number;
  /** The item being done, or null when none is. */
  current: TodoItem | null;
  rows: TodoRow[];
  /** Finished items folded into the first line; 0 when each has its own. */
  foldedDone: number;
  /** Items after the last line. */
  foldedAhead: number;
}

/** The mark of an item. In a list nobody works on any more nothing is being done: such an item was left open. */
export function markOf(item: TodoItem, live: boolean): TodoMark {
  if (item.status === 'done') return 'done';
  return item.status === 'doing' && live ? 'doing' : 'todo';
}

export function pictureOf(items: readonly TodoItem[], live: boolean, all = false): TodoPicture {
  const marks = items.map((i) => markOf(i, live));
  const done = marks.filter((m) => m === 'done').length;
  const doing = marks.indexOf('doing');
  const open = marks.findIndex((m) => m !== 'done');
  const leading = open === -1 ? items.length : open;
  const foldedDone = !all && leading > DONE_SHOWN ? leading : 0;
  const from = foldedDone;
  const upTo = all ? items.length : Math.min(items.length, Math.max(doing, open, 0) + AHEAD_SHOWN);
  // The arm reaches the item being done, or else the last of the finished items it began with.
  const tip = doing !== -1 ? doing : leading - 1;
  const place = (at: number): TodoRow['arm'] => (at === tip ? 'tip' : at < tip ? 'through' : 'ahead');
  const rows: TodoRow[] = items.slice(from, upTo).map((item, i) => {
    const at = from + i;
    return { at, text: item.text, mark: marks[at] as TodoMark, arm: place(at) };
  });
  if (foldedDone > 0) rows.unshift({ at: -1, text: '', mark: 'done', arm: place(foldedDone - 1) });
  return {
    done,
    total: items.length,
    current: items[doing] ?? null,
    rows,
    foldedDone,
    foldedAhead: items.length - Math.max(upTo, from),
  };
}

/** Where the arm runs, in the 40 px beside the words. */
const LEFT = 17;
/** The middle of the arm where one line meets the next. */
function middle(k: number): number {
  return LEFT + 2.6 * Math.sin(k * 1.9 + 0.6);
}

/** Half as thick as the arm is where line `k` begins, on its way to a tip on line `tip`. */
function half(k: number, tip: number): number {
  return 11.5 - 6.5 * (k / Math.max(tip, 1));
}

/** The underside is the right part of the arm, as a share of its half width from the middle. */
const UNDER = 0.12;

const n = (x: number): string => x.toFixed(2);

export interface ArmPart {
  body: string;
  /** The pale underside, where the suckers sit. */
  under: string;
  edges: string;
}

/** A piece from one line to the next, `h` high: its left and its right edge, each a soft S. */
function piece(a: number, p: number, b: number, q: number, h: number): ArmPart {
  const down = (x: number, y: number): string => `M${n(x)} 0C${n(x)} ${n(h * 0.4)} ${n(y)} ${n(h * 0.6)} ${n(y)} ${n(h)}`;
  const up = (x: number, y: number): string => `L${n(y)} ${n(h)}C${n(y)} ${n(h * 0.6)} ${n(x)} ${n(h * 0.4)} ${n(x)} 0Z`;
  return {
    body: down(a - p, b - q) + up(a + p, b + q),
    under: down(a + p * UNDER, b + q * UNDER) + up(a + p, b + q),
    edges: down(a - p, b - q) + down(a + p, b + q),
  };
}

/** A sucker: where it sits and how large it is. It hangs over the edge of the underside. */
export interface Sucker {
  x: number;
  size: number;
}

function sucker(x: number, r: number, share: number): Sucker {
  return { x: x + r * 0.62, size: Math.max(5, r * share) };
}

/** The arm over the whole height of line `k` (0 to 100), with one sucker level with the words and one between the lines. */
export function through(k: number, tip: number): ArmPart & { at: Sucker; below: Sucker } {
  const [a, b] = [middle(k), middle(k + 1)];
  const [p, q] = [half(k, tip), half(k + 1, tip)];
  return { ...piece(a, p, b, q, 100), at: sucker((a + b) / 2, (p + q) / 2, 1.12), below: sucker(b, q, 0.95) };
}

/** The end of the arm, curled round the mark of line `k`, in a box 34 px high. */
export function curl(k: number, tip: number): ArmPart {
  const a = middle(k);
  const p = half(k, tip);
  const outer = `M${n(a - p)} 0C${n(a - p)} 6 4.6 8.6 4.6 17.4C4.6 25.6 10.4 31 17.6 31C25 31 30.4 25.4 30.4 18.6C30.4 12.6 26.6 8.6 21.8 9`;
  const inner = `C24.8 10.8 25.8 14.4 25.4 18.2C24.8 22.8 21.6 25.6 17.6 25.6C12.8 25.6 10 22 10.2 17.2C10.4 11.2 ${n(a + p)} 8 ${n(a + p)} 0`;
  return {
    body: `${outer}${inner}Z`,
    under: `M${n(a + p * UNDER)} 0C${n(a + p * UNDER)} 7 7.6 10.4 7.6 17.3C7.6 23.8 12 28.2 17.6 28.2C23.4 28.2 27.9 23.8 27.9 18.5C27.9 13.6 25.4 9.6 21.8 9${inner}Z`,
    edges: `${outer}${inner}`,
  };
}

/** Where the arm comes from: out of the left edge, 28 px away at most, and down into the first line. 34 px high. */
export function root(tip: number): ArmPart {
  const a = middle(0);
  const p = half(0, tip);
  const top = `M-30 4C-6 1 ${n(a + p)} 6 ${n(a + p)} 34`;
  const low = `L${n(a - p)} 34C${n(a - p)} 30 -4 27 -30 30`;
  return {
    body: `${top}${low}Z`,
    under: `M-30 4C-6 1 ${n(a + p)} 6 ${n(a + p)} 34L${n(a + p * UNDER)} 34C${n(a + p * UNDER)} 16 -6 12 -30 14Z`,
    edges: `${top}M${n(a - p)} 34C${n(a - p)} 30 -4 27 -30 30`,
  };
}
