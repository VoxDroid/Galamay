/**
 * Where the suckers of the to-do list's arm are drawn (Suckers.svelte): one
 * for each item up to `SUCKERS_MAX`, past that each stands for a run of items.
 */
import type { TodoStatus } from '../../shared/protocol.ts';

export const SUCKERS_MAX = 12;

export interface Sucker {
  status: TodoStatus;
  x: number;
  y: number;
  r: number;
}

/** A run of items: done when all are, where the AI is when one of them is, else to do. */
function together(run: readonly TodoStatus[]): TodoStatus {
  if (run.includes('doing')) return 'doing';
  return run.every((s) => s === 'done') ? 'done' : 'todo';
}

export function suckerSpots(statuses: readonly TodoStatus[]): Sucker[] {
  const n = Math.min(statuses.length, SUCKERS_MAX);
  const runs = Array.from({ length: n }, (_, i) => together(statuses.slice(Math.floor((i * statuses.length) / n), Math.floor(((i + 1) * statuses.length) / n))));
  return runs.map((status, i) => {
    // The arm thins toward its tip, and the suckers with it, along its underside.
    const at = n === 1 ? 0 : i / (n - 1);
    return { status, x: 8 + i * 17, y: 12 - at, r: 6.5 - 2 * at };
  });
}
