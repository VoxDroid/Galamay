// The History screen's filter, over the rows already loaded: nothing is
// asked of the engine.
import { say } from '../generated/i18n/tr.ts';
import { chatWords, siteKey } from './chat.ts';
import { TASK_LOOK } from './text.ts';
import type { HistoryRow, HistoryState } from './types.ts';

export type StateFilter = HistoryState | 'all';
/** A site as `siteKey` gives it (empty for rows without one), or every site. */
export type SiteFilter = string;
export const ANY_SITE = '*';

/**
 * The rows that match, in their order. `text` matches the request, the
 * reason, the state's word and the chat's site and title, ignoring case;
 * several words must all match. `site` keeps the rows of one site.
 */
export function filterHistory(rows: readonly HistoryRow[], text: string, state: StateFilter, site: SiteFilter = ANY_SITE): HistoryRow[] {
  const words = text.toLocaleLowerCase().split(/\s+/u).filter((w) => w !== '');
  return rows.filter((r) => {
    if (state !== 'all' && r.state !== state) return false;
    if (site !== ANY_SITE && siteKey(r.chat) !== site) return false;
    if (words.length === 0) return true;
    const hay = [r.goal ?? '', say(r.reason ?? ''), TASK_LOOK[r.state].word, r.chat ? chatWords(r.chat).full : ''].join('\n').toLocaleLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

/** The states the rows are in, in the order of TASK_LOOK, with how many each. */
export function statesIn(rows: readonly HistoryRow[]): { state: HistoryState; count: number }[] {
  const counts = new Map<HistoryState, number>();
  for (const r of rows) counts.set(r.state, (counts.get(r.state) ?? 0) + 1);
  return (Object.keys(TASK_LOOK) as HistoryState[])
    .flatMap((s) => {
      const count = counts.get(s);
      return count === undefined ? [] : [{ state: s, count }];
    });
}
