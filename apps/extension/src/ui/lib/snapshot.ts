/**
 * Each snapshot from the background is a new copy of everything. A step that
 * did not change keeps the object the panel already drew, so only the steps
 * that changed are drawn again: with hundreds of steps, drawing all of them
 * for every message made the panel fall far behind the task.
 */
import type { Card } from '../../shared/protocol.ts';
import type { Snapshot, TaskView } from '../../shared/internal.ts';

/** The text of a card, to tell whether it changed. */
const shape = new WeakMap<Card, string>();
function textOf(c: Card): string {
  let s = shape.get(c);
  if (s === undefined) {
    s = JSON.stringify(c);
    shape.set(c, s);
  }
  return s;
}

function sameList(a: readonly string[] | undefined, b: readonly string[] | undefined): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  return a.every((x, i) => x === b[i]);
}

function keepTask(prev: TaskView | undefined, next: TaskView): TaskView {
  if (!prev) return next;
  const before = new Map(prev.cards.map((c) => [c.id, c]));
  const cards = next.cards.map((c) => {
    const old = before.get(c.id);
    return old !== undefined && textOf(old) === textOf(c) ? old : c;
  });
  const unchangedCards = cards.length === prev.cards.length && cards.every((c, i) => c === prev.cards[i]);
  const out: TaskView = { ...next, cards: unchangedCards ? prev.cards : cards };
  if (prev.paths !== undefined && sameList(prev.paths, next.paths)) out.paths = prev.paths;
  return out;
}

/** `next`, with every step and list that did not change since `prev` kept as the same object. */
export function keepUnchanged(prev: Snapshot | null, next: Snapshot): Snapshot {
  if (!prev) return next;
  const before = new Map(prev.tasks.map((t) => [t.task, t]));
  return { ...next, tasks: next.tasks.map((t) => keepTask(before.get(t.task), t)) };
}
