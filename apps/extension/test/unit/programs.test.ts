// @vitest-environment jsdom
/**
 * The programs the AI runs in a chat: how one ended, the list with Stop on
 * each running one, and what an older app's answer is said as.
 */
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ProcessesStrip from '../../src/ui/components/ProcessesStrip.svelte';
import { processEnd } from '../../src/ui/lib/text.ts';
import { parsePanelMessage } from '../../src/shared/internal.ts';
import { validateEngineMessage, validateExtensionMessage } from '../../src/shared/validate.ts';
import type { ProcessEntry } from '../../src/shared/protocol.ts';
import { all, button, clear, click, one, show, words } from './component-fake.svelte.ts';

afterEach(() => {
  clear();
  vi.useRealTimers();
});

const entry = (more: Partial<ProcessEntry> = {}): ProcessEntry => ({ id: 'p1', command: 'npm run dev', running: true, state: 'running', started_at: 0, running_ms: 1000, ...more });

describe('how a program ended', () => {
  it.each<[string, ProcessEntry['ended'], string]>([
    ['exited with code 0', undefined, 'ok'],
    ['exited with code 3', undefined, 'failed'],
    ['exited with code -1', undefined, 'failed'],
    ['could not start: no such file', undefined, 'failed'],
    ['stopped by the user', undefined, 'stopped'],
    ['stopped at its time limit', undefined, 'stopped'],
    ['ended when Galamay stopped', undefined, 'stopped'],
    ['ended', undefined, 'stopped'],
    ['exited with code 3', 'ok', 'ok'],
    ['anything', 'failed', 'failed'],
  ])('%s (%s) is %s', (state, ended, expected) => {
    expect(processEnd({ state, ...(ended === undefined ? {} : { ended }) })).toBe(expected);
  });

  it('comes on the wire as ok, failed or stopped; another word is left out', () => {
    const list = (ended: unknown) => validateEngineMessage({ v: 3, type: 'processes', id: 'e1', tab: 1, chat: 'c1', list: [{ ...entry({ running: false }), ended }] });
    for (const ended of ['ok', 'failed', 'stopped']) {
      const r = list(ended);
      expect(r.ok && r.value.type === 'processes' ? r.value.list[0]?.ended : null).toBe(ended);
    }
    const other = list('vanished');
    expect(other.ok && other.value.type === 'processes' ? other.value.list[0] : null).not.toHaveProperty('ended');
  });
});

describe('stopping a program', () => {
  it('is asked by its tab and id, on the wire and from the panel', () => {
    expect(validateExtensionMessage({ v: 3, type: 'stop_process', id: 'x1', tab: 4, process: 'p3' }).ok).toBe(true);
    for (const bad of [{ tab: 4 }, { tab: 4, process: '' }, { process: 'p3' }, { tab: 4, process: 'p'.repeat(17) }]) {
      expect(validateExtensionMessage({ v: 3, type: 'stop_process', id: 'x1', ...bad }).ok).toBe(false);
    }
    expect(parsePanelMessage({ k: 'stop_process', tab: 4, process: 'p3' })).toEqual({ k: 'stop_process', tab: 4, process: 'p3' });
    for (const bad of [{ tab: -1, process: 'p' }, { tab: 1.5, process: 'p' }, { tab: 1, process: '' }, { tab: 1, process: 3 }, { tab: 1 }]) {
      expect(parsePanelMessage({ k: 'stop_process', ...bad })).toBeNull();
    }
  });

  it('offers Stop on each running one and folds the ended ones away, red only for a failure', () => {
    const stop = vi.fn();
    const list = [entry(), entry({ id: 'p2', running: false, state: 'stopped by the user' }), entry({ id: 'p3', running: false, state: 'exited with code 1' })];
    show(ProcessesStrip, { processes: { at: Date.now(), list }, stop });
    const rows = all('process');
    expect(rows.map((r) => r.querySelector('[data-palette]')?.getAttribute('data-palette'))).toEqual(['running', 'waiting', 'failed']);
    expect(rows[0]?.closest('details')).toBeNull();
    expect(rows[1]?.closest('details')).toBe(one('processes-ended'));
    expect(words('processes-ended')).toContain('2 programs ended');
    expect(all('process-stop')).toHaveLength(1);
    expect(button('process-stop').getAttribute('aria-label')).toBe('Stop npm run dev');
    click('process-stop');
    expect(stop).toHaveBeenCalledExactlyOnceWith('p1');
    expect(one('process-note')).toBeNull();
  });

  it('cannot be pressed while the app is away, and says under its row why one was not stopped', () => {
    const stop = vi.fn();
    const live = show(ProcessesStrip, { processes: { at: Date.now(), list: [entry()] }, stop, connected: false, note: undefined as { process: string; text: string } | undefined });
    expect(button('process-stop').disabled).toBe(true);
    live['note'] = { process: 'p1', text: 'Update the Galamay app to stop it from here.' };
    flushSync();
    expect(words('process-note')).toBe('Update the Galamay app to stop it from here.');
  });
});
