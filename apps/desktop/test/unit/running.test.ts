// Running: each program on one line with its Stop and its ports, what opens
// under it, and the scheduled messages below.
import { flushSync } from 'svelte';
import { describe, expect, it } from 'vitest';
import ProcessesScreen from '../../src/screens/ProcessesScreen.svelte';
import SchedulesScreen from '../../src/screens/SchedulesScreen.svelte';
import { endedAs, folderName, portNumbers, shortCommand } from '../../src/lib/running.ts';
import type { ProcessInfo, ScheduleInfo, Unattended } from '../../src/lib/types.ts';
import { HOSTILE, allByTestId, byTestId, chatLabel, click, injected, proc, render, settle, snapshot, started } from './helpers.ts';

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

async function screen(processes: ProcessInfo[], value?: Unattended) {
  const s = await started(snapshot({ processes, chat_access: [{ chat: chatLabel(), access: 'full', own: false, plan: false, open: true }] }));
  s.backend.processes.mockResolvedValue(processes);
  if (value) s.backend.unattended.mockResolvedValue(value);
  const shown = render(ProcessesScreen, { app: s.app });
  await settle();
  const rows = (): HTMLElement[] => allByTestId(shown.target, 'process-row');
  const open = (n: number): Promise<void> => press(rows()[n]?.querySelector('.row-btn') as Element);
  return { ...s, ...shown, rows, open };
}

const text = (el: Element | null | undefined): string => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

const unattended = (over: Partial<Unattended> = {}): Unattended => ({ schedules: [], away: [], told: false, update_extension: false, helpers: [], takes_told: false, ...over });

describe('A command in few words', () => {
  const run = (program: string, args: string[], line = 'the line'): string => shortCommand(proc({ program, args, line }));

  it('is the typed line of a shell, and else the program by its name with its arguments', () => {
    expect(run('C:/Program Files/PowerShell/7/pwsh.exe', ['-NoLogo', '-NoProfile', '-NonInteractive', '-Command', 'npm run dev\nnpm test'])).toBe('npm run dev npm test');
    expect(run('/usr/bin/bash', ['-c', 'make all'])).toBe('make all');
    expect(run('C:\\Windows\\System32\\CMD.EXE', ['/d', '/C', 'dir'])).toBe('dir');
    // A shell started another way is named as any program is.
    expect(run('/bin/sh', ['build.sh'])).toBe('sh build.sh');
    expect(run('/bin/sh', ['-c'])).toBe('sh -c');
    expect(run('C:/Program Files/nodejs/npm.cmd', ['run', 'dev'])).toBe('npm run dev');
    expect(run('/usr/bin/node', [])).toBe('node');
  });

  it('is what the engine says, or the line of a program from an earlier run', () => {
    expect(shortCommand(proc({ short: 'npm   run dev' }))).toBe('npm run dev');
    expect(shortCommand(proc({ program: '', args: [], line: 'python  serve.py' }))).toBe('python serve.py');
  });

  it('comes with the folder by its name, and each port once', () => {
    expect(folderName('C:/Users/me/Projects/site/')).toBe('site');
    expect(folderName('C:\\Work')).toBe('Work');
    expect(folderName('/')).toBe('/');
    const at = (port: number, address: string) => ({ port, address, pid: 1, name: 'node' });
    expect(portNumbers(proc({ ports: [at(5173, '127.0.0.1'), at(5173, '::1'), at(24678, '::1')] }))).toEqual([5173, 24678]);
    const bare = proc();
    delete bare.ports;
    expect(portNumbers(bare)).toEqual([]);
  });

  it('failed only when it ended by itself and not well', () => {
    const how = (over: Partial<ProcessInfo>): string => endedAs(proc({ running: false, ...over }));
    expect(how({ exit_code: 0, state: 'exited with code 0' })).toBe('ok');
    expect(how({ exit_code: 1, state: 'exited with code 1' })).toBe('failed');
    expect(how({ state: 'ended' })).toBe('failed');
    expect(how({ state: 'could not start: not found' })).toBe('failed');
    expect(how({ state: 'stopped: too much output' })).toBe('failed');
    expect(how({ state: 'stopped by you' })).toBe('stopped');
    expect(how({ state: 'stopped at its time limit' })).toBe('stopped');
    // The engine's word wins, and nothing of an earlier run is called a failure.
    expect(how({ ended: 'stopped', exit_code: 1 })).toBe('stopped');
    expect(how({ ended: 'ok', state: 'ended' })).toBe('ok');
    expect(how({ ended: null, exit_code: 2 })).toBe('failed');
    expect(how({ ended: 'failed', earlier: true })).toBe('stopped');
  });
});

describe('A row at rest', () => {
  const ports = [{ port: 5173, address: '127.0.0.1', pid: 4300, name: 'node.exe' }];

  it('says the command, the folder and how long, and has its own Stop and port', async () => {
    const running = proc({ ports });
    const { backend, rows } = await screen([running]);
    const row = rows()[0] as HTMLElement;
    expect(text(byTestId(row, 'process-command'))).toBe('npm run dev');
    expect(text(byTestId(row, 'process-folder'))).toBe('site');
    expect(text(byTestId(row, 'process-elapsed'))).toBe('running for 5 s');
    expect(row.dataset['palette']).toBe('running');
    expect(absent(row, 'process-state')).toBe(true);
    expect(absent(row, 'process-chat')).toBe(true);

    const port = byTestId(row, 'process-port');
    expect(text(port)).toBe('localhost:5173');
    await press(port);
    expect(backend.openPort).toHaveBeenCalledWith(5173);
    expect(absent(row, 'process-error')).toBe(true);
    backend.openPort.mockRejectedValueOnce({ code: 'failed', message: 'No browser could be opened.' });
    await press(port);
    expect(text(byTestId(row, 'process-error'))).toContain('No browser could be opened.');
    await press(byTestId(row, 'process-error').querySelector('button') as Element);
    expect(absent(row, 'process-error')).toBe(true);

    const stop = byTestId(row, 'process-stop');
    expect(stop.getAttribute('aria-label')).toBe('Stop npm run dev');
    backend.stopProcess.mockRejectedValueOnce({ code: 'failed', message: '' });
    await press(stop);
    expect(text(byTestId(row, 'process-error'))).toContain('That did not work.');
    expect(document.activeElement).toBe(byTestId(row, 'process-stop'));
  });

  it('is stopped by one press, and keeps the focus once the button is gone', async () => {
    const running = proc();
    const { backend, target, rows } = await screen([running]);
    backend.processes.mockResolvedValue([proc({ running: false, state: 'stopped by you', stopped_by: 'user' })]);
    await press(byTestId(target, 'process-stop'));
    expect(backend.stopProcess).toHaveBeenCalledWith('p1');
    const row = rows()[0] as HTMLElement;
    expect(text(byTestId(row, 'process-state'))).toBe('stopped by you');
    expect(row.dataset['palette']).toBe('waiting');
    expect(document.activeElement).toBe(row.querySelector('.row-btn'));
    expect(absent(target, 'process-note')).toBe(true);
    expect(text(byTestId(target, 'processes-empty'))).toBe('Nothing is running.');
  });

  it('marks only a real failure as failed, in words and a mark', async () => {
    const { rows } = await screen([
      proc({ id: 'p1', running: false, exit_code: 1, state: 'exited with code 1', running_ms: 61_000 }),
      proc({ id: 'p2', task: 't2', running: false, exit_code: 0, state: 'exited with code 0' }),
      proc({ id: '', task: 't0', earlier: true, running: false, state: 'left running when Galamay quit', program: '', args: [], line: 'old-server', ports }),
    ]);
    const [bad, good, old] = rows() as [HTMLElement, HTMLElement, HTMLElement];
    expect(bad.dataset['palette']).toBe('failed');
    expect(byTestId(bad, 'process-state').querySelector('svg')).not.toBeNull();
    expect(text(byTestId(bad, 'process-elapsed'))).toBe('ran for 1 min 1 s');
    expect(good.dataset['palette']).toBe('done');
    expect(byTestId(good, 'process-state').querySelector('svg')).toBeNull();
    expect(old.dataset['palette']).toBe('waiting');
    expect(text(byTestId(old, 'process-elapsed'))).toContain('started ');
    for (const row of [bad, good, old]) {
      expect(absent(row, 'process-stop')).toBe(true);
      expect(absent(row, 'process-port')).toBe(true);
    }
  });

  it('has no Stop for a program the engine gives no id', async () => {
    const { target } = await screen([proc({ id: '' })]);
    expect(absent(target, 'process-stop')).toBe(true);
  });

  it('names the chat only when several chats have programs', async () => {
    const { rows } = await screen([
      proc({ chat_label: chatLabel() }),
      proc({ id: 'p2', task: 't2', chat: 'chat2', tab: 2, chat_label: chatLabel({ chat: 'chat2', title: 'Other' }) }),
    ]);
    expect(rows().map((r) => text(byTestId(r, 'process-chat')))).toEqual(['Grok: Fix the importer', 'Grok: Other']);
  });

  it('shows a command and a folder of an AI as text', async () => {
    const { target } = await screen([proc({ short: HOSTILE.html, cwd: HOSTILE.rtl })]);
    expect(injected(target)).toEqual([]);
    expect(text(byTestId(target, 'process-folder'))).toContain('\\u{202E}');
  });
});

describe('Another page naming a program', () => {
  it('opens its row with the focus on it, once', async () => {
    const { app, rows } = await screen([proc(), proc({ id: 'p2', task: 't2' })]);
    app.showProcess('p2');
    await settle();
    expect(app.screen).toBe('processes');
    expect(app.openedProcess).toBeNull();
    const second = rows()[1] as HTMLElement;
    expect(second.querySelector('.row-btn')?.getAttribute('aria-expanded')).toBe('true');
    expect(document.activeElement).toBe(second.querySelector('.row-btn'));
  });

  it('is put away when there is no such program', async () => {
    const { app, target } = await screen([proc()]);
    app.showProcess('p9');
    await settle();
    expect(app.openedProcess).toBeNull();
    expect(absent(target, 'process-detail')).toBe(true);
  });
});

describe('An opened row', () => {
  it('has the output first, then what can be done, then details that are closed', async () => {
    const p = proc({ tab: 3, log_problem: 'The log is full.' });
    const { backend, target, open } = await screen([p]);
    await open(0);
    const detail = byTestId(target, 'process-detail');
    const order = [...detail.querySelectorAll('[data-testid]')].map((el) => el.getAttribute('data-testid'));
    expect(order.indexOf('process-output')).toBeLessThan(order.indexOf('process-restart'));
    expect(order.indexOf('process-restart')).toBeLessThan(order.indexOf('process-more'));
    expect(byTestId<HTMLDetailsElement>(detail, 'process-more').open).toBe(false);
    expect(text(byTestId(detail, 'process-log-problem'))).toBe('The log is full.');
    expect(text(byTestId(detail, 'process-program'))).toBe('C:/Program Files/nodejs/npm.cmd');
    expect(text(byTestId(detail, 'process-line'))).toBe(p.line);
    // A background program is not waited for.
    expect(absent(detail, 'process-more-time')).toBe(true);

    await press(byTestId(detail, 'process-ask'));
    expect(backend.tellAboutProcess).toHaveBeenCalledWith('p1', '');
    expect(text(byTestId(target, 'process-note'))).toContain('Sent to the chat.');
    const send = byTestId<HTMLButtonElement>(detail, 'process-tell-send');
    expect(send.disabled).toBe(true);
    const note = byTestId<HTMLTextAreaElement>(detail, 'process-tell-note');
    note.value = 'Use port 4000';
    note.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    byTestId<HTMLFormElement>(detail, 'process-tell-form').requestSubmit();
    await settle();
    expect(backend.tellAboutProcess).toHaveBeenLastCalledWith('p1', 'Use port 4000');
    expect(note.value).toBe('');
  });

  it('starts it again at once, with the focus back on the button', async () => {
    const { backend, target, open } = await screen([proc()]);
    await open(0);
    await press(byTestId(target, 'process-restart'));
    expect(backend.restartProcess).toHaveBeenCalledWith('p1');
    expect(text(byTestId(target, 'process-note'))).toContain('Started again.');
    expect(document.activeElement).toBe(byTestId(target, 'process-restart'));
  });
});

describe('The details of a program from an earlier run', () => {
  it('have its line and folder, and no program, id or way to write to its chat', async () => {
    const { target, open } = await screen([proc({ id: '', task: 't0', earlier: true, running: false, program: '', args: [], line: 'old-server', pid: null, log: null })]);
    await open(0);
    const detail = byTestId(target, 'process-detail');
    expect(text(byTestId(detail, 'process-line'))).toBe('old-server');
    for (const id of ['process-program', 'process-pid', 'process-output', 'process-restart', 'process-ask', 'process-tell-form', 'process-limit', 'process-open-log']) {
      expect(absent(detail, id)).toBe(true);
    }
  });
});

describe('Scheduled messages under Running', () => {
  const schedule: ScheduleInfo = {
    id: 's1',
    name: 'Morning check',
    text: 'Run the tests.',
    chat: chatLabel(),
    chat_open: true,
    when: { kind: 'hours', hours: 2 },
    paused: false,
    failures: 0,
  };

  it('is a section: a button, and the rules only beside the form', async () => {
    const { target } = await screen([], unattended());
    const section = byTestId(target, 'schedules');
    expect(text(section.querySelector('h2'))).toBe('Scheduled');
    expect(absent(section, 'schedules-back')).toBe(true);
    expect(absent(section, 'schedules-empty')).toBe(true);
    expect(section.querySelector('.explain')).toBeNull();
    expect(section.querySelector('ul')).toBeNull();
    const add = byTestId(section, 'schedule-add');
    expect(text(add)).toBe('Schedule a message');
    await press(add);
    expect(section.querySelectorAll('.explain')).toHaveLength(2);
    expect(byTestId(section, 'schedule-form')).toBeTruthy();
  });

  it('lists what is scheduled', async () => {
    const { target } = await screen([], unattended({ schedules: [schedule] }));
    expect(text(byTestId(target, 'schedule-row'))).toContain('Morning check');
  });

  it('is also a page of its own, with a way back to Running', async () => {
    const { app, backend } = await started();
    backend.unattended.mockResolvedValue(unattended());
    app.screen = 'schedules';
    const { target } = render(SchedulesScreen, { app });
    await settle();
    expect(text(target.querySelector('h1'))).toBe('Scheduled messages');
    expect(text(byTestId(target, 'schedules-empty'))).toBe('No scheduled messages yet.');
    await press(byTestId(target, 'schedules-back'));
    expect(app.screen).toBe('processes');
  });
});
