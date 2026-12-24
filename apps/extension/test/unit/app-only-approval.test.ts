// @vitest-environment jsdom
/**
 * A call of `clipboard.read` or `screen.capture` shows what only the Galamay
 * app may show, so the app refuses an Allow from the side panel. The panel
 * offers Deny only for such a call, with one line saying where it can be
 * allowed, and takes "Allow all" away while one is waiting.
 */
import { describe, expect, it } from 'vitest';
import { render } from './render-body.ts';
import type { CallPreview } from '../../src/shared/protocol.ts';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';
import { APP_ONLY_WORDS, appOnly } from '../../src/ui/lib/text.ts';

const base = {
  call_id: 'c1',
  tool: 'fs.write',
  summary: 'Write a.txt',
  risk: 'write' as const,
  reversible: true,
  reason: 'r',
  effects: [{ op: 'write' as const, path: 'C:/a.txt' }],
  preview: 'P'.repeat(43),
};
const external = {
  ...base,
  risk: 'external' as const,
  reversible: false,
  effects: [{ op: 'call' as const, path: 'Galamay/clipboard.read' }],
  external: { server: 'Galamay', tool: 'clipboard.read', arguments: '{}', complete: true, read_only: true, destructive: false },
};

function draw(calls: CallPreview[]): string {
  const noop = (): void => undefined;
  return render(TaskPanel, {
    props: {
      task: {
        task: 't',
        tab: 1,
        state: 'waiting_approval',
        reason: null,
        cards: [],
        approval: { calls, sent: {} },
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
}

describe('calls only the app can allow', () => {
  it('knows the two tools', () => {
    expect(appOnly({ tool: 'clipboard.read' })).toBe(true);
    expect(appOnly({ tool: 'screen.capture' })).toBe(true);
    expect(appOnly({ tool: 'clipboard.write' })).toBe(false);
    expect(appOnly({ tool: 'fs.write' })).toBe(false);
  });

  it('shows Deny and one line, and no Allow, for a clipboard read', () => {
    const body = draw([{ ...external, tool: 'clipboard.read' }]);
    expect(body).toContain('data-testid="deny-call"');
    expect(body).not.toContain('data-testid="allow-call"');
    expect(body).toContain('data-testid="app-only-note"');
    expect(body).toContain(APP_ONLY_WORDS);
  });

  it('does the same for a screen capture', () => {
    const body = draw([{ ...external, tool: 'screen.capture' }]);
    expect(body).not.toContain('data-testid="allow-call"');
    expect(body).toContain('data-testid="app-only-note"');
  });

  it('keeps Allow for a clipboard write and any other call', () => {
    const body = draw([{ ...external, tool: 'clipboard.write' }]);
    expect(body).toContain('data-testid="allow-call"');
    expect(body).not.toContain('data-testid="app-only-note"');
    expect(draw([base])).toContain('data-testid="allow-call"');
  });

  it('takes Allow all away while one is waiting, and keeps Deny all', () => {
    const body = draw([base, { ...external, call_id: 'c2', tool: 'screen.capture' }]);
    expect(body).not.toContain('data-testid="allow-all"');
    expect(body).toContain('data-testid="deny-all"');
    expect(body).toContain('data-testid="app-only-batch"');
    // The ordinary call of the pair still has its own Allow.
    expect(body).toContain('data-testid="allow-call"');
  });
});
