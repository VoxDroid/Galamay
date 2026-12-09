// The History screen's filter, over the rows already loaded: nothing is
// asked of the engine.
import { TASK_LOOK } from './text.ts';
import type { HistoryRow, HistoryState } from './types.ts';

export type StateFilter = HistoryState | 'all';

/**
 * The rows that match, in their order. `text` matches the request, the
 * reason and the state's word, ignoring case; several words must all match.
 */
export function filterHistory(rows: readonly HistoryRow[], text: string, state: StateFilter): HistoryRow[] {
  const words = text.toLocaleLowerCase().split(/\s+/u).filter((w) => w !== '');
  return rows.filter((r) => {
    if (state !== 'all' && r.state !== state) return false;
    if (words.length === 0) return true;
    const hay = [r.goal ?? '', r.reason ?? '', TASK_LOOK[r.state].word].join('\n').toLocaleLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

/** The states the rows are in, in the order of TASK_LOOK, with how many each. */
export function statesIn(rows: readonly HistoryRow[]): { state: HistoryState; count: number }[] {
  const counts = new Map<HistoryState, number>();
  for (const r of rows) counts.set(r.state, (counts.get(r.state) ?? 0) + 1);
  return (Object.keys(TASK_LOOK) as HistoryState[])
    .filter((s) => counts.has(s))
    .map((s) => ({ state: s, count: counts.get(s) ?? 0 }));
}
