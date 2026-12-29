/**
 * The one line that says what Galamay is doing: what it reads when parts of
 * it are not known, what of it may reach the chat page, and what is taken of
 * an activity that comes from another part of the extension.
 */
import { describe, expect, it } from 'vitest';
import {
  NOT_SENT_WORDS,
  PAUSED_PAGE_WORDS,
  activityText,
  deriveActivity,
  pageActivity,
  readActivity,
  ticks,
  type Activity,
  type ActivityInput,
} from '../../src/shared/activity.ts';

const base: ActivityInput = { state: 'running', reason: null, cards: [], runningSince: new Map(), typing: false, held: false };
const card = { id: 'k1', tool: 'render', summary: 'Render the scene.', status: 'running' as const };

describe('what is shown of a task', () => {
  it('a pause without a reason says only that it is paused', () => {
    const a = deriveActivity({ ...base, state: 'paused' });
    expect(a).toEqual({ kind: 'paused', reason: '' });
    expect(activityText(a as Activity, 0)).toBe('Paused');
    expect(activityText({ kind: 'paused' }, 0)).toBe('Paused');
  });

  it('a running call with a time limit counts down to it', () => {
    const a = deriveActivity({ ...base, cards: [{ ...card, started_at: 1000, ends_at: 71_000, progress: { done: 3, total: 10 } }] });
    expect(a).toEqual({ kind: 'running', call: 'Render the scene.', tool: 'render', since: 1000, endsAt: 71_000, progress: '3 of 10', count: '3 of 10' });
    expect(activityText(a as Activity, 6000)).toBe('Running: Render the scene, 3 of 10, 5 s, 1 min 5 s left');
    // Past its limit no time is left to name.
    expect(activityText(a as Activity, 80_000)).toBe('Running: Render the scene, 3 of 10, 1 min 19 s');
  });

  it('a call whose start is not known shows no time', () => {
    expect(deriveActivity({ ...base, cards: [card] })).toEqual({ kind: 'running', call: 'Render the scene.', tool: 'render' });
  });

  it("the app's words stand for what it says it does, with the call only while one runs", () => {
    const ai = deriveActivity({ ...base, cards: [card], engine: { kind: 'planning', text: '' } });
    expect(ai).toEqual({ kind: 'ai' });
    const waiting = deriveActivity({ ...base, engine: { kind: 'waiting_for_ai', text: 'Waiting for the answer of the AI' } });
    expect(activityText(waiting as Activity, 0)).toBe('Waiting for the answer of the AI');
  });
});

describe('the words of a running call', () => {
  it.each<[string, Activity, string]>([
    ['nothing is known of it', { kind: 'running' }, 'Running'],
    ['its summary is empty', { kind: 'running', call: '' }, 'Running'],
    ["the page's short form names the tool, said in words", { kind: 'running', call: 'fs.list' }, 'List a folder'],
    ["the page's short form names a tool nobody knows, which stays as it is", { kind: 'running', call: 'x.y' }, 'Running: x.y'],
    ["the app's own words come first, without their full stop", { kind: 'running', text: 'Listing the folder.', call: 'x' }, 'Listing the folder'],
    ["a server's own message is not read as a count", { kind: 'running', tool: 'render', count: '3 of 10', progress: 'Frame 3 of 10' }, 'Running, Frame 3 of 10'],
  ])('when %s', (_when, a, words) => {
    expect(activityText(a, 0)).toBe(words);
  });
});

describe('what of it the chat page may show', () => {
  it('nothing when nothing is going on', () => {
    expect(pageActivity(null)).toBeNull();
  });

  it('of a running call only the tool, the counts and the times, never words that can name files', () => {
    const a: Activity = { kind: 'running', text: 'Reading C:/x', call: 'Read C:/x', tool: 'fs.read', progress: 'C:/x 1', count: '1 of 2', since: 5, endsAt: 9 };
    expect(pageActivity(a)).toEqual({ kind: 'running', call: 'fs.read', progress: '1 of 2', since: 5, endsAt: 9 });
    expect(pageActivity({ kind: 'running', call: 'Read C:/x', progress: 'C:/x' })).toEqual({ kind: 'running' });
  });

  it('of a pause a fixed sentence, or that the results were not sent', () => {
    expect(pageActivity({ kind: 'paused', reason: 'C:/x was not found', text: 'C:/x' })).toEqual({ kind: 'paused', reason: PAUSED_PAGE_WORDS });
    expect(pageActivity({ kind: 'paused', sendNow: true })).toEqual({ kind: 'paused', reason: NOT_SENT_WORDS });
  });

  it('of a wait its numbers, and of the rest only its kind', () => {
    const resend = { at: 1000, attempt: 1, of: 2 };
    expect(pageActivity({ kind: 'held', resend, text: 't' })).toEqual({ kind: 'held', resend });
    expect(pageActivity({ kind: 'held', text: 't' })).toEqual({ kind: 'held' });
    expect(pageActivity({ kind: 'approval', text: 't' })).toEqual({ kind: 'approval' });
  });

  it('a wait with a time to it ticks', () => {
    expect(ticks({ kind: 'held', resend: { at: 1, attempt: 1, of: 2 } })).toBe(true);
    expect(ticks({ kind: 'held' })).toBe(false);
    expect(ticks(null)).toBe(false);
  });
});

describe('an activity from another part of the extension', () => {
  const full = {
    kind: 'running',
    text: 't',
    call: 'c',
    progress: 'p',
    tool: 'o',
    count: 'n',
    since: 1,
    endsAt: 2,
    reason: 'r',
    canContinue: true,
    sendNow: true,
  };

  it('is taken with its known fields only', () => {
    expect(readActivity({ ...full, path: 'C:/x' })).toEqual(full);
  });

  it.each([null, undefined, 'ai', 7, {}, { kind: 1 }, { kind: 'dancing' }])('%j is not one', (x) => {
    expect(readActivity(x)).toBeNull();
  });

  it('leaves out every field that is too long or of the wrong sort', () => {
    const long = (n: number): string => 'x'.repeat(n);
    const bad = {
      kind: 'running',
      text: long(501),
      call: long(201),
      progress: long(201),
      tool: long(201),
      count: 5,
      since: Number.NaN,
      endsAt: '2',
      reason: long(501),
      canContinue: 'yes',
      sendNow: 1,
    };
    expect(readActivity(bad)).toEqual({ kind: 'running' });
    expect(readActivity({ kind: 'ai', text: 1, call: 2, progress: 3, since: '1', endsAt: Number.POSITIVE_INFINITY, reason: null })).toEqual({ kind: 'ai' });
  });

  it.each([
    ['no time', { attempt: 1, of: 2 }],
    ['a time before time began', { at: -1, attempt: 1, of: 2 }],
    ['a time that never comes', { at: Number.POSITIVE_INFINITY, attempt: 1, of: 2 }],
    ['no try', { at: 1, of: 2 }],
    ['half a try', { at: 1, attempt: 0.5, of: 2 }],
    ['a try before the first', { at: 1, attempt: -1, of: 2 }],
    ['no number of tries', { at: 1, attempt: 1 }],
    ['half a number of tries', { at: 1, attempt: 1, of: 1.5 }],
    ['no tries at all', { at: 1, attempt: 0, of: 0 }],
    ['endless tries', { at: 1, attempt: 1, of: 11 }],
  ])('keeps no wait with %s', (_what, resend) => {
    expect(readActivity({ kind: 'held', resend })).toEqual({ kind: 'held' });
  });

  it('keeps no wait that is not an object', () => {
    expect(readActivity({ kind: 'held', resend: null })).toEqual({ kind: 'held' });
    expect(readActivity({ kind: 'held', resend: 'soon' })).toEqual({ kind: 'held' });
  });
});
