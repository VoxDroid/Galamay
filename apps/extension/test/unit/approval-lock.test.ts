// @vitest-environment jsdom
/**
 * The side panel's approval buttons stay locked until the end of what a call
 * will change has been on screen, then ARM_DELAY_MS more, with the same rule
 * as the desktop app (apps/desktop/src/lib/approval.ts), so a request that
 * appears under the pointer (the next step's, after "Allow all") cannot be
 * clicked through.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { render } from './render-body.ts';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';
import { ARM_DELAY_MS, ArmedCalls } from '../../src/ui/lib/seen.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('arming', () => {
  it('uses the desktop app timing: 700 ms after the end of the list was seen', () => {
    expect(ARM_DELAY_MS).toBe(700);
  });

  it('a call is locked until its list was seen, and for 700 ms after', () => {
    const changes: number[] = [];
    const arm = new ArmedCalls(() => changes.push(1));
    expect(arm.isArmed('c1')).toBe(false);
    vi.advanceTimersByTime(5000);
    expect(arm.isArmed('c1')).toBe(false);
    arm.seen('c1');
    vi.advanceTimersByTime(ARM_DELAY_MS - 1);
    expect(arm.isArmed('c1')).toBe(false);
    vi.advanceTimersByTime(1);
    expect(arm.isArmed('c1')).toBe(true);
    expect(changes).toHaveLength(1);
    // Seen again: nothing starts over.
    arm.seen('c1');
    vi.advanceTimersByTime(ARM_DELAY_MS);
    expect(changes).toHaveLength(1);
  });

  it('the next request is locked again, whatever was armed before', () => {
    const arm = new ArmedCalls(() => undefined);
    arm.seen('c1');
    vi.advanceTimersByTime(ARM_DELAY_MS);
    expect(arm.isArmed('c1')).toBe(true);
    expect(arm.isArmed('c2')).toBe(false);
  });

  it('a panel closed meanwhile arms nothing later', () => {
    const changes: number[] = [];
    const arm = new ArmedCalls(() => changes.push(1));
    arm.seen('c1');
    arm.dispose();
    vi.advanceTimersByTime(ARM_DELAY_MS * 2);
    expect(changes).toEqual([]);
  });
});

describe('the buttons as first drawn', () => {
  const call = {
    call_id: 'c1',
    tool: 'fs.write',
    summary: 'Write a.txt',
    risk: 'write' as const,
    reversible: true,
    reason: 'r',
    effects: [{ op: 'write' as const, path: 'C:/a.txt' }],
    preview: 'P'.repeat(43),
  };
  const noop = (): void => undefined;
  const body = render(TaskPanel, {
    props: {
      task: {
        task: 't',
        tab: 1,
        state: 'waiting_approval',
        reason: null,
        cards: [],
        approval: { calls: [call, { ...call, call_id: 'c2' }], sent: {} },
        undo: null,
        error: null,
        updatedAt: 0,
        session: 'S1',
      },
      connected: true,
      session: 'S1',
      decide: noop,
      stop: noop,
      undo: noop,
    },
  }).body;

  it('are locked, and say why, until what will change was read', () => {
    for (const id of ['allow-call', 'deny-call', 'allow-all', 'deny-all']) {
      expect(body).toMatch(new RegExp(`<button[^>]*disabled[^>]*data-testid="${id}"`));
    }
    expect(body).toContain('Read what will change first.');
    expect(body).toContain('Scroll through every change to unlock these buttons.');
    expect(body.match(/class="end[^"]*"/g)).toHaveLength(2);
  });
});

describe('a few simple changes', () => {
  const move = (id: string, reason = 'shared reason'): Record<string, unknown> => ({
    call_id: id,
    tool: 'fs.move',
    summary: `Move ${id}`,
    risk: 'write',
    reversible: true,
    reason,
    effects: [{ op: 'move', from: `C:/x/${id}.txt`, to: `C:/x/Text/${id}.txt` }],
    preview: 'P'.repeat(43),
  });
  const draw = (calls: unknown[]): string =>
    render(TaskPanel, {
      props: {
        task: {
          task: 't',
          tab: 1,
          state: 'waiting_approval',
          reason: null,
          cards: [],
          approval: { calls: calls as never, sent: {} },
          undo: null,
          error: null,
          updatedAt: 0,
          session: 'S1',
        },
        connected: true,
        session: 'S1',
        decide: () => undefined,
        stop: () => undefined,
        undo: () => undefined,
      },
    }).body;

  it('are rows that keep both paths and the lock, and say once what they share', () => {
    const body = draw([move('c1'), move('c2', 'its own reason'), move('c3')]);
    expect(body.match(/shared reason/g)).toHaveLength(1);
    expect(body.match(/data-testid="row-reason"/g)).toHaveLength(1);
    expect(body).toContain('its own reason');
    expect(body.match(/data-testid="effect-from"/g)).toHaveLength(3);
    expect(body.match(/data-testid="effect-to"/g)).toHaveLength(3);
    expect(body.match(/<button[^>]*disabled[^>]*data-testid="allow-call"/g)).toHaveLength(3);
    expect(body.match(/class="end[^"]*"/g)).toHaveLength(3);
  });

  it('stay whole cards when there are only two', () => {
    expect(draw([move('c1'), move('c2')])).not.toContain('rows-note');
  });
});
