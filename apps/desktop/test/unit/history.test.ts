import { describe, expect, it } from 'vitest';
import { filterHistory, statesIn } from '../../src/lib/history.ts';
import { row } from './helpers.ts';

const rows = [
  row({ task: 't1', goal: 'Write the shopping list', state: 'done' }),
  row({ task: 't2', goal: 'Sort the Downloads folder', state: 'failed', reason: 'The disk is full.' }),
  row({ task: 't3', goal: null, state: 'stopped', reason: 'Stopped from the Galamay app.' }),
  row({ task: 't4', goal: 'Write the packing list', state: 'done' }),
];
const ids = (r: { task: string }[]): string[] => r.map((x) => x.task);

describe('The history filter', () => {
  it('keeps every row, in order, when empty', () => {
    expect(ids(filterHistory(rows, '', 'all'))).toEqual(['t1', 't2', 't3', 't4']);
    expect(ids(filterHistory(rows, '   ', 'all'))).toEqual(['t1', 't2', 't3', 't4']);
  });

  it('matches words in the request and the reason, ignoring case, all words together', () => {
    expect(ids(filterHistory(rows, 'write', 'all'))).toEqual(['t1', 't4']);
    expect(ids(filterHistory(rows, 'WRITE packing', 'all'))).toEqual(['t4']);
    expect(ids(filterHistory(rows, 'disk', 'all'))).toEqual(['t2']);
    expect(ids(filterHistory(rows, 'galamay app', 'all'))).toEqual(['t3']);
    expect(ids(filterHistory(rows, 'nothing like this', 'all'))).toEqual([]);
  });

  it('matches the word of the state as shown', () => {
    expect(ids(filterHistory(rows, 'failed', 'all'))).toEqual(['t2']);
    expect(ids(filterHistory(rows, 'stopped', 'all'))).toEqual(['t3']);
  });

  it('narrows to one state, with words or without', () => {
    expect(ids(filterHistory(rows, '', 'done'))).toEqual(['t1', 't4']);
    expect(ids(filterHistory(rows, 'shopping', 'done'))).toEqual(['t1']);
    expect(ids(filterHistory(rows, 'shopping', 'failed'))).toEqual([]);
  });

  it('lists the states present, in the order of the chips, with counts', () => {
    expect(statesIn(rows)).toEqual([
      { state: 'done', count: 2 },
      { state: 'stopped', count: 1 },
      { state: 'failed', count: 1 },
    ]);
    expect(statesIn([])).toEqual([]);
  });
});
