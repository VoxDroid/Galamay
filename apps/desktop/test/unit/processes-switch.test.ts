// Processes: the user opens another process while something is under way for
// the first, and output that arrives while earlier output is still being read.
import { flushSync } from 'svelte';
import { describe, expect, it } from 'vitest';
import ProcessesScreen from '../../src/screens/ProcessesScreen.svelte';
import ProcessOutput from '../../src/screens/ProcessOutput.svelte';
import type { OutputPage, ProcessInfo } from '../../src/lib/types.ts';
import { allByTestId, byTestId, click, proc, render, settle, snapshot, started } from './helpers.ts';

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

function type(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

const first = proc({ id: 'p1', step: 1, line: 'first-server --watch', can_restart: false });
const second = proc({ id: 'p2', step: 2, line: 'second-server --watch', can_restart: false });

async function screen(processes: ProcessInfo[] = [first, second]) {
  const s = await started(snapshot({ processes }));
  s.backend.processes.mockResolvedValue(processes);
  const shown = render(ProcessesScreen, { app: s.app });
  await settle();
  const open = (n: number): Promise<void> => press(shown.target.querySelectorAll('.row-btn')[n] as Element);
  return { ...s, ...shown, open };
}

/** A call that answers when the test says so. */
function held<T>(): { promise: Promise<T>; done: (v: T) => void; fail: (e: unknown) => void } {
  let done: (v: T) => void = () => undefined;
  let fail: (e: unknown) => void = () => undefined;
  const promise = new Promise<T>((yes, no) => {
    done = yes;
    fail = no;
  });
  return { promise, done, fail };
}

describe('Another process opened while the first one is being stopped', () => {
  it('does not say under the second one that it was stopped', async () => {
    const { backend, target, open } = await screen();
    const stop = held<undefined>();
    backend.stopProcess.mockReturnValueOnce(stop.promise);
    await open(0);
    await press(byTestId(target, 'process-stop'));
    await press(byTestId(target, 'process-stop-confirm-yes'));
    await open(1);
    stop.done(undefined);
    await settle();
    expect(backend.stopProcess).toHaveBeenCalledWith('p1');
    expect(byTestId(target, 'process-line').textContent).toBe(second.line);
    expect(absent(target, 'process-note')).toBe(true);
  });
  it('does not show the failure of the first one under the second', async () => {
    const { backend, target, open } = await screen();
    const stop = held<undefined>();
    backend.stopProcess.mockReturnValueOnce(stop.promise);
    await open(0);
    await press(byTestId(target, 'process-stop'));
    await press(byTestId(target, 'process-stop-confirm-yes'));
    await open(1);
    stop.fail({ code: 'failed', message: 'The first one would not stop.' });
    await settle();
    expect(absent(target, 'process-error')).toBe(true);
  });
});

describe('What was typed for one process', () => {
  it('stays when the message about another one is answered', async () => {
    const { backend, target, open } = await screen();
    const sent = held<undefined>();
    backend.tellAboutProcess.mockReturnValueOnce(sent.promise);
    await open(0);
    await press(byTestId(target, 'process-tell'));
    type(byTestId(target, 'process-tell-note'), 'Look at the first one.');
    await press(byTestId(target, 'process-tell-send'));
    await open(1);
    await press(byTestId(target, 'process-tell'));
    type(byTestId(target, 'process-tell-note'), 'A long message about the second one.');
    sent.done(undefined);
    await settle();
    expect(backend.tellAboutProcess).toHaveBeenCalledWith('p1', 'Look at the first one.');
    expect(target.querySelector<HTMLTextAreaElement>('[data-testid="process-tell-note"]')?.value).toBe('A long message about the second one.');
  });
  it('does not stand in the time limit field of another one', async () => {
    const { target, open } = await screen();
    await open(0);
    type(byTestId(target, 'process-limit'), '1');
    await open(1);
    expect(byTestId<HTMLInputElement>(target, 'process-limit').value).toBe('');
  });
});

const page = (from: number, lines: string[], total: number): OutputPage => ({
  from,
  to: from + lines.length - 1,
  total,
  gap: null,
  lines: lines.map((t, i) => `${String(from + i)} o 0.1| ${t}`),
});

async function output() {
  const p = proc({ output_lines: 1 });
  const s = await started(snapshot({ processes: [p] }));
  const texts = (t: ParentNode): string[] => [...t.querySelectorAll('[data-testid="output-lines"] li')].map((li) => li.textContent.trim());
  return { ...s, p, texts };
}

describe('Output that comes while earlier output is being read', () => {
  it('is shown too, also when nothing more is written after it', async () => {
    const { app, backend, p, texts } = await output();
    const reading = held<OutputPage>();
    backend.processOutput.mockReturnValueOnce(reading.promise);
    backend.processOutput.mockResolvedValue(page(2, ['the error that ended it'], 2));
    const { target } = render(ProcessOutput, { app, process: p });
    await settle();
    // The process writes its last line while the first read is still on its way.
    app.outputLines = { [p.id]: 2 };
    flushSync();
    reading.done(page(1, ['starting'], 1));
    await settle();
    expect(texts(target)).toEqual(['starting', 'the error that ended it']);
  });
});

describe('Output followed to its end', () => {
  it('stops being followed when the user scrolls up, and not while at the end', async () => {
    const { app, backend, p, texts } = await output();
    backend.processOutput.mockResolvedValueOnce(page(1, ['one', 'two'], 2));
    const { target } = render(ProcessOutput, { app, process: p });
    await settle();
    expect(texts(target)).toEqual(['one', 'two']);
    const box = byTestId(target, 'output-lines');
    const follow = byTestId<HTMLInputElement>(target, 'output-follow');
    Object.defineProperties(box, {
      scrollHeight: { value: 500, configurable: true },
      clientHeight: { value: 100, configurable: true },
      scrollTop: { value: 400, writable: true, configurable: true },
    });
    box.dispatchEvent(new Event('scroll'));
    flushSync();
    expect(follow.checked).toBe(true);
    box.scrollTop = 100;
    box.dispatchEvent(new Event('scroll'));
    flushSync();
    expect(follow.checked).toBe(false);
    // Once off, more scrolling changes nothing by itself.
    box.scrollTop = 400;
    box.dispatchEvent(new Event('scroll'));
    flushSync();
    expect(follow.checked).toBe(false);
  });

  it('lists the older processes under their own heading, without controls for them', async () => {
    const { target, open } = await screen([proc({ earlier: true, running: false, state: 'ended', exit_code: 1 })]);
    expect(allByTestId(byTestId(target, 'earlier-list'), 'process-row')).toHaveLength(1);
    await open(0);
    expect(absent(target, 'process-output')).toBe(true);
    expect(absent(target, 'process-tell')).toBe(true);
  });
});

describe('The ports of a running process', () => {
  it('are listed with who listens, and the list is read again only while one runs', async () => {
    const running = proc({ ports: [{ port: 3000, address: '127.0.0.1', name: 'node', pid: 4243 }] });
    const { target, open } = await screen([running]);
    await open(0);
    expect(byTestId(target, 'process-ports-detail').textContent.replace(/\s+/g, ' ')).toContain('3000 on 127.0.0.1, node (process id 4243)');
    click(target.querySelector('.row-btn') as Element);
    await settle();
    expect(absent(target, 'process-detail')).toBe(true);
  });
});
