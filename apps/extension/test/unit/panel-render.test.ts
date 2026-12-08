/**
 * Card and approval content comes from the user's computer and from model
 * output. These tests render the components and check that hostile content
 * comes out as escaped text, never as markup.
 */
import { describe, expect, it } from 'vitest';
import { render } from 'svelte/server';
import CardItem from '../../src/ui/components/CardItem.svelte';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';
import { CARD_STATUSES, type Card } from '../../src/shared/protocol.ts';
import type { TaskView } from '../../src/shared/internal.ts';
import { cardStatusText, diffLines, linkStatusText, pairFailureText } from '../../src/ui/lib/text.ts';

const EVIL = '<img src=x onerror="alert(1)"><script>alert(2)</script>';

const evilCard: Card = {
  id: 'c1',
  call_id: 'c1',
  tool: `fs.read${EVIL}`,
  summary: `Read ${EVIL}`,
  status: 'done',
  reversible: true,
  detail: { kind: 'diff', text: `+${EVIL}\n-old` },
  raw: EVIL,
};

function noMarkup(html: string): void {
  expect(html).not.toContain('<script');
  expect(html).not.toContain('<img');
  expect(html).toContain('&lt;script>');
}

describe('side panel rendering', () => {
  it('renders every card field as text', () => {
    const { body } = render(CardItem, { props: { card: evilCard } });
    noMarkup(body);
    for (const kind of ['text', 'list', 'error'] as const) {
      const c: Card = { ...evilCard, detail: { kind, text: EVIL, items: [EVIL] } };
      noMarkup(render(CardItem, { props: { card: c } }).body);
    }
  });

  it('renders approvals (calls, reasons, effects) as text', () => {
    const task: TaskView = {
      task: 't',
      tab: 1,
      state: 'waiting_approval',
      reason: EVIL,
      cards: [evilCard],
      approval: {
        calls: [
          {
            call_id: 'c1',
            tool: EVIL,
            summary: EVIL,
            risk: 'delete',
            reversible: false,
            reason: EVIL,
            effects: [
              { op: 'move', from: EVIL, to: EVIL },
              { op: 'delete', path: EVIL },
            ],
          },
        ],
        decided: {},
      },
      undo: { pending: false, restored: 0, failed: [{ step: 1, path: EVIL, reason: EVIL }] },
      error: EVIL,
      updatedAt: 0,
    };
    const noop = (): void => undefined;
    const { body } = render(TaskPanel, { props: { task, connected: true, decide: noop, stop: noop, undo: noop } });
    noMarkup(body);
    expect(body).toContain('data-testid="approval"');
    expect(body).toContain('data-testid="stop"');
    // Both effect shapes: from and to for move, one path for delete.
    expect(body).toMatch(/data-op="move"[\s\S]*data-testid="effect-from"[\s\S]*data-testid="effect-to"/);
    expect(body).toMatch(/data-op="delete"[\s\S]*data-testid="effect-path"/);
  });

  it('names every card status with a word, skipped included', () => {
    for (const s of CARD_STATUSES) expect(cardStatusText(s)).toMatch(/^[a-z ]+$/);
    expect(cardStatusText('skipped')).toBe('skipped');
  });
});

describe('panel text helpers', () => {
  it('tags diff lines', () => {
    expect(diffLines('+a\n-b\n c\n+++ x\n--- y').map((d) => d.kind)).toEqual(['add', 'del', 'ctx', 'ctx', 'ctx']);
  });

  it('describes every link state and pairing failure in words', () => {
    expect(linkStatusText({ kind: 'app_not_running', retryInMs: 1500 })).toContain('not running');
    expect(linkStatusText({ kind: 'pairing_failed', reason: 'bad_code', message: '' })).toContain('code is wrong');
    expect(pairFailureText('pairing_closed', '')).toContain('Start pairing again');
    expect(pairFailureText('error', 'engine says no')).toBe('engine says no');
  });
});
