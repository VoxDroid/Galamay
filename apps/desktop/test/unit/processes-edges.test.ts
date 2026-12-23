// Processes and their output: every control of an opened one, the questions
// answered with no, what is said when a control fails, and long output.
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ProcessesScreen from '../../src/screens/ProcessesScreen.svelte';
import ProcessOutput from '../../src/screens/ProcessOutput.svelte';
import type { ProcessInfo, Snapshot } from '../../src/lib/types.ts';
import { buttonByText, byTestId, click, entry, proc, render, settle, snapshot, started } from './helpers.ts';

const refused = { code: 'failed', message: 'That process could not be reached.' };

async function screen(processes: ProcessInfo[], over: Partial<Snapshot> = {}) {
  const s = await started(snapshot({ processes, ...over }));
  return { ...s, ...render(ProcessesScreen, { app: s.app }) };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

const openFirst = async (t: HTMLElement): Promise<void> => press(t.querySelector('.row-btn') as Element);

function type(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

afterEach(() => {
  vi.useRealTimers();
});

describe('An opened process', () => {
  it('shows what there is to know of it', async () => {
    const p = proc({ restarts: 1, detached: true, log_problem: 'The log is full.', limit_left_ms: 90_000, exit_code: null });
    const s = await started(snapshot({ processes: [p] }));
    s.backend.journal.mockResolvedValue([entry({ step: 1, tool: 'proc.run', allowed_by: { by: 'user' } })]);
    const { target } = render(ProcessesScreen, { app: s.app });
    await openFirst(target);
    expect(byTestId(target, 'process-restarts').textContent).toBe('Once');
    expect(byTestId(target, 'process-allowed-by').textContent).toBe('You allowed this.');
    expect(byTestId(target, 'process-limit-left').textContent).toContain('stops in 1 min');
    expect(byTestId(target, 'process-detail').textContent).toContain('It keeps running.');
    expect(byTestId(target, 'process-detail').textContent).toContain('The log is full.');
    await openFirst(target);
    expect(absent(target, 'process-detail')).toBe(true);
  });

  it('counts down the time left while it runs, never below nothing', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'Date'] });
    const { target } = await screen([proc({ limit_left_ms: 3_000 })]);
    await openFirst(target);
    expect(byTestId(target, 'process-limit-left').textContent).toBe('stops in 3 s');
    vi.advanceTimersByTime(2000);
    flushSync();
    expect(byTestId(target, 'process-limit-left').textContent).toBe('stops in 1 s');
    vi.advanceTimersByTime(5000);
    flushSync();
    expect(byTestId(target, 'process-limit-left').textContent).toBe('stops in 0 s');
  });

  it('gives a foreground one more time, or puts it in the background, and says so or why not', async () => {
    const { backend, target } = await screen([proc({ background: false })]);
    await openFirst(target);
    await press(byTestId(target, 'process-more-time'));
    expect(backend.moreTime).toHaveBeenCalledWith('p1', 300);
    expect(byTestId(target, 'process-note').textContent).toContain('5 more minutes');
    await press(buttonByText(byTestId(target, 'process-note'), 'Dismiss'));
    expect(absent(target, 'process-note')).toBe(true);
    await press(byTestId(target, 'process-to-background'));
    expect(backend.toBackground).toHaveBeenCalledWith('p1');
    expect(byTestId(target, 'process-note').textContent).toContain('It runs in the background now.');
    backend.moreTime.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'process-more-time'));
    expect(byTestId(target, 'process-error').textContent).toContain(refused.message);
    // No word of success beside a failure.
    expect(absent(target, 'process-note')).toBe(true);
    await press(buttonByText(byTestId(target, 'process-error'), 'Dismiss'));
    expect(absent(target, 'process-error')).toBe(true);
  });

  it('takes a time limit in minutes and clears it, and refuses what is no number of minutes', async () => {
    const { backend, target } = await screen([proc({ limit_left_ms: 60_000 })]);
    await openFirst(target);
    const limit = byTestId<HTMLInputElement>(target, 'process-limit');
    const submit = async (): Promise<void> => {
      await settle();
      limit.form?.requestSubmit();
      await settle();
    };
    for (const bad of ['', '0', '-3']) {
      type(limit, bad);
      await submit();
      expect(byTestId(target, 'process-error').textContent).toContain('Type a number of minutes');
    }
    expect(backend.setProcessLimit).not.toHaveBeenCalled();
    type(limit, '2');
    await submit();
    expect(backend.setProcessLimit).toHaveBeenLastCalledWith('p1', 120);
    expect(byTestId(target, 'process-note').textContent).toContain('2 minutes after it started');
    await press(byTestId(target, 'process-limit-clear'));
    expect(backend.setProcessLimit).toHaveBeenLastCalledWith('p1', null);
    expect(byTestId(target, 'process-note').textContent).toContain('No time limit now.');
  });

  it('opens its log, and says when it could not', async () => {
    const { backend, target } = await screen([proc()]);
    await openFirst(target);
    await press(byTestId(target, 'process-open-log'));
    expect(backend.openProcessLog).toHaveBeenCalledTimes(1);
    backend.openProcessLog.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'process-open-log'));
    expect(byTestId(target, 'process-error').textContent).toContain(refused.message);
  });

  it('leaves it alone when a question is answered with no', async () => {
    const { backend, target } = await screen([proc()]);
    await openFirst(target);
    await press(byTestId(target, 'process-stop'));
    await press(buttonByText(byTestId(target, 'process-stop-confirm'), 'Cancel'));
    expect(backend.stopProcess).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(byTestId(target, 'process-stop'));
    await press(byTestId(target, 'process-restart'));
    await press(buttonByText(byTestId(target, 'process-restart-confirm'), 'Cancel'));
    expect(backend.restartProcess).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(byTestId(target, 'process-restart'));
    await press(byTestId(target, 'process-tell'));
    await press(buttonByText(byTestId(target, 'process-tell-form'), 'Cancel'));
    expect(backend.tellAboutProcess).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(byTestId(target, 'process-tell'));
  });

  it('stays open when a restart gives it a new step', async () => {
    const { backend, target } = await screen([proc()]);
    await openFirst(target);
    backend.processes.mockResolvedValue([proc({ step: 9, restarts: 1 })]);
    await press(byTestId(target, 'process-restart'));
    await press(byTestId(target, 'process-restart-confirm-yes'));
    expect(byTestId(target, 'process-restarts').textContent).toBe('Once');
    expect(byTestId(target, 'process-note').textContent).toContain('Started again.');
  });

  it('reads the list again only while one of this run runs', async () => {
    vi.useFakeTimers();
    const { app, backend, destroy } = await screen([proc({ running: false }), proc({ id: '', task: 't0', earlier: true })]);
    await vi.advanceTimersByTimeAsync(1000);
    const before = backend.processes.mock.calls.length;
    await vi.advanceTimersByTimeAsync(15_000);
    expect(backend.processes.mock.calls.length).toBe(before);
    destroy();
    expect(app.processes).toHaveLength(2);
  });
});

describe('The output of a process', () => {
  const line = (n: number, stream = 'o'): string => `${String(n)} ${stream} 0.5| line ${String(n)}`;

  async function output(answer: (from: number) => { lines: string[]; to: number; total: number; gap?: string | null }, total = 3) {
    const s = await started();
    s.backend.processOutput.mockImplementation((_id: string, from: number) => Promise.resolve({ from, gap: null, ...answer(from) }));
    const shown = render(ProcessOutput, { app: s.app, process: proc({ output_lines: total }) });
    await settle();
    return { ...s, ...shown };
  }

  /** `lines` lines from the start, then nothing more. */
  const whole = (lines: string[]) => (from: number) => (from === 1 ? { lines, to: lines.length, total: lines.length } : { lines: [], to: from - 1, total: lines.length });

  it('marks error lines, keeps a line of another shape, and says what was left out', async () => {
    const { target } = await output((from) => ({ lines: from === 1 ? [line(1), line(2, 'e'), 'no such shape'] : [], to: 3, total: 3, gap: 'Older lines are in the log only.' }));
    const rows = [...byTestId(target, 'output-lines').querySelectorAll('li')];
    expect(rows.map((r) => r.dataset['err'])).toEqual(['false', 'true', 'false']);
    expect(rows[1]?.textContent).toContain('Error output:');
    expect(rows[2]?.textContent).toContain('no such shape');
    expect(byTestId(target, 'output-gap').textContent).toBe('Older lines are in the log only.');
  });

  it('shows only the newest lines of a long output and says so', async () => {
    const total = 2500;
    const { backend, target } = await output((from) => {
      const to = Math.min(total, from + 499);
      return { lines: Array.from({ length: Math.max(0, to - from + 1) }, (_, i) => line(from + i)), to, total };
    }, total);
    // It starts near the end, not at the first line.
    expect(backend.processOutput).toHaveBeenNthCalledWith(1, 'p1', 2001, 500);
    expect(byTestId(target, 'output-lines').querySelectorAll('li')).toHaveLength(500);
  });

  it('drops the oldest beyond two thousand lines', async () => {
    const { app, backend, target } = await output(() => ({ lines: [], to: 0, total: 0 }), 0);
    const at = 1;
    backend.processOutput.mockImplementation((_id: string, from: number) => {
      const to = Math.min(at + 2099, from + 499);
      return Promise.resolve({ from, gap: null, to, total: at + 2099, lines: Array.from({ length: Math.max(0, to - from + 1) }, (_, i) => line(from + i)) });
    });
    app.outputLines = { p1: 1 };
    await settle();
    await settle();
    const rows = byTestId(target, 'output-lines').querySelectorAll('li');
    expect(rows.length).toBe(2000);
    expect(rows[rows.length - 1]?.textContent).toContain('line 2100');
    expect(target.textContent).toMatch(/Only the newest 2,?000 lines are shown here/);
  });

  it('asks once at a time, and again when the process writes more', async () => {
    const { app, backend, target } = await output(whole([line(1)]), 1);
    expect(byTestId(target, 'output-lines').textContent).toContain('line 1');
    let answer: () => void = () => {};
    backend.processOutput.mockClear();
    backend.processOutput.mockImplementation(
      (_id: string, from: number) => new Promise((resolve) => (answer = () => resolve({ from, to: from - 1, lines: [], total: 1, gap: null }))),
    );
    app.outputLines = { p1: 2 };
    await settle();
    app.outputLines = { p1: 3 };
    await settle();
    expect(backend.processOutput).toHaveBeenCalledTimes(1);
    expect(backend.processOutput).toHaveBeenCalledWith('p1', 2, 500);
    answer();
    await settle();
    app.outputLines = { p1: 4 };
    await settle();
    expect(backend.processOutput).toHaveBeenCalledTimes(2);
  });

  it('says why it could not be read, and that there is none', async () => {
    const s = await started();
    s.backend.processOutput.mockRejectedValueOnce(refused);
    const { target } = render(ProcessOutput, { app: s.app, process: proc() });
    await settle();
    expect(byTestId(target, 'output-error').textContent).toContain(refused.message);
    expect(byTestId(target, 'output-none').textContent).toBe('No output yet.');
    await press(buttonByText(byTestId(target, 'output-error'), 'Dismiss'));
    expect(absent(target, 'output-error')).toBe(true);
  });

  it('stops following the end once the reader scrolls up, and follows again when asked', async () => {
    const { target } = await output(whole([line(1), line(2)]), 2);
    const box = byTestId(target, 'output-lines');
    const follow = byTestId<HTMLInputElement>(target, 'output-follow');
    const scrolled = vi.fn();
    box.scrollTo = scrolled;
    Object.defineProperties(box, { scrollHeight: { value: 500, configurable: true }, clientHeight: { value: 100, configurable: true } });
    const at = async (top: number): Promise<void> => {
      box.scrollTop = top;
      box.dispatchEvent(new Event('scroll'));
      await settle();
    };
    await at(400);
    expect(follow.checked).toBe(true);
    await at(100);
    expect(follow.checked).toBe(false);
    await at(100);
    expect(scrolled).not.toHaveBeenCalled();
    await press(follow);
    expect(follow.checked).toBe(true);
    expect(scrolled).toHaveBeenCalledWith({ top: 500 });
  });
});
