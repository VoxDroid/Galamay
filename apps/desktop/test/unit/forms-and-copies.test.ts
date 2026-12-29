// What is copied from the screens, the choices of a form taken back, and
// controls of a process or a message that are not met every day.
import { flushSync } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import CommandView from '../../src/lib/components/CommandView.svelte';
import ProcessesScreen from '../../src/screens/ProcessesScreen.svelte';
import ProcessOutput from '../../src/screens/ProcessOutput.svelte';
import SchedulesScreen from '../../src/screens/SchedulesScreen.svelte';
import ServersScreen from '../../src/screens/ServersScreen.svelte';
import StartFailure from '../../src/screens/StartFailure.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import StepCard from '../../src/screens/StepCard.svelte';
import type { ProcessInfo, ScheduleInfo, Snapshot, Unattended } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, chatLabel, click, entry, fakeClipboard, proc, render, row, scope, settle, snapshot, started, status } from './helpers.ts';

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

describe('A copy button', () => {
  it('copies the command line with hidden characters written out', async () => {
    const copied = fakeClipboard();
    const command = { program: 'node', args: ['a'], line: 'node a\u{202e}b', background: false, wait_secs: 30, at_limit: 'background' as const };
    const { target } = render(CommandView, { command, folder: null });
    await press(byTestId(target, 'command-line-copy'));
    expect(copied).toEqual(['node a\\u{202E}b']);
  });

  it('copies the note of a step', async () => {
    const copied = fakeClipboard();
    const { target } = render(StepCard, { entry: entry({ note: 'Kept a copy.' }), busy: false, onundo: vi.fn() });
    await press(byTestId(target, 'step-note-copy'));
    expect(copied).toEqual(['Kept a copy.']);
  });

  it('copies the first thing to ask', async () => {
    const copied = fakeClipboard();
    const s = await started(snapshot({ scopes: [scope()], status: status({ paired_origin: 'chrome-extension://abcdefghijklmnopabcdefghijklmnop', connected: true }) }));
    const { target } = render(StatusScreen, { app: s.app, go: vi.fn() });
    await settle();
    await press([...byTestId(target, 'try-it').querySelectorAll('.try-actions button')][1] as Element);
    expect(copied).toEqual(['List what is in my folder and tell me what each file is.']);
  });

  it('copies the output shown, and says where a part of it is missing', async () => {
    const copied = fakeClipboard();
    const p = proc({ output_lines: 3 });
    const s = await started(snapshot({ processes: [p] }));
    s.backend.processOutput.mockResolvedValue({ from: 2, to: 3, total: 3, gap: 'The first line is gone.', lines: ['2 o 0.1| two', '3 e 0.2| three'] });
    const { target } = render(ProcessOutput, { app: s.app, process: p });
    await settle();
    await press(byTestId(target, 'output-copy'));
    expect(copied).toEqual(['two\nthree']);
    expect(byTestId(target, 'output-gap').textContent).toBe('The first line is gone.');
    // Scrolled up, so not followed: what comes is added without moving the list.
    const box = byTestId(target, 'output-lines');
    Object.defineProperties(box, { scrollHeight: { value: 500 }, clientHeight: { value: 100 } });
    box.dispatchEvent(new Event('scroll'));
    await settle();
    const scrolled = vi.spyOn(Element.prototype, 'scrollTo');
    s.app.outputLines = { [p.id]: 4 };
    await settle();
    expect(scrolled).not.toHaveBeenCalled();
    scrolled.mockRestore();
  });
});

describe('A process that has ended', () => {
  async function opened(over: Partial<ProcessInfo>) {
    const p = proc(over);
    const s = await started(snapshot({ processes: [p] }));
    s.backend.processes.mockResolvedValue([p]);
    const { target } = render(ProcessesScreen, { app: s.app });
    await press(target.querySelector('.row-btn') as Element);
    return { ...s, target, p };
  }

  it('has no process id or log to show when there is none, and can be started again', async () => {
    const { target, backend } = await opened({ running: false, state: 'ended', exit_code: 0, pid: null, log: null, can_restart: true });
    expect(absent(target, 'process-pid')).toBe(true);
    expect(absent(target, 'process-open-log')).toBe(true);
    await press(byTestId(target, 'process-restart'));
    expect(backend.restartProcess).toHaveBeenCalledWith('p1');
  });

  it('is not opened again by a restart that answers after its row was closed', async () => {
    const { target, backend } = await opened({ can_restart: true });
    let done: () => void = () => undefined;
    backend.restartProcess.mockImplementationOnce(() => new Promise((yes) => (done = () => yes(undefined))));
    await press(byTestId(target, 'process-restart'));
    await press(target.querySelector('.row-btn') as Element);
    done();
    await settle();
    expect(absent(target, 'process-detail')).toBe(true);
  });
});

const schedule = (over: Partial<ScheduleInfo> = {}): ScheduleInfo => ({
  id: 's1',
  name: 'Morning check',
  text: 'Run the tests.',
  chat: chatLabel(),
  chat_open: true,
  when: { kind: 'days', days: [1], time: '09:00' },
  paused: false,
  failures: 0,
  ...over,
});

describe('The form of a scheduled message', () => {
  async function screen(value: Partial<Unattended>, over: Partial<Snapshot> = {}) {
    const access = [chatLabel(), chatLabel({ chat: 'chat2', title: 'Another' })].map((chat) => ({ chat, access: 'full' as const, own: false, plan: false, open: true }));
    const s = await started(snapshot({ chat_access: access, ...over }));
    s.backend.unattended.mockResolvedValue({ schedules: [], away: [], told: true, update_extension: false, helpers: [], takes_told: false, ...value });
    const { target } = render(SchedulesScreen, { app: s.app });
    await settle();
    return { ...s, target };
  }

  it('sends the chat, the text and the times chosen last', async () => {
    const { target, backend, app } = await screen({});
    await press(byTestId(target, 'schedule-add'));
    const set = (id: string, value: string): void => {
      const el = byTestId<HTMLInputElement>(target, id);
      el.value = value;
      el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? 'change' : 'input', { bubbles: true }));
      flushSync();
    };
    set('schedule-name', 'Night');
    const select = byTestId<HTMLSelectElement>(target, 'schedule-chat');
    set('schedule-chat', (select.options[1] as HTMLOptionElement).value);
    await press(byTestId(target, 'schedule-source-prompt'));
    await press(byTestId(target, 'schedule-source-text'));
    set('schedule-text', 'Look again.');
    await press(byTestId(target, 'schedule-hours'));
    await press(byTestId(target, 'schedule-days'));
    app.prompts = null;
    flushSync();
    await press(byTestId(target, 'schedule-save'));
    expect(backend.saveSchedule).toHaveBeenCalledWith(expect.objectContaining({ name: 'Night', chat: 'chat2', text: 'Look again.', when: expect.objectContaining({ kind: 'days' }) as unknown }));
  });

  it('keeps the prompt chosen when the prompts are read again, and offers to go on with a paused one', async () => {
    const prompts = [{ name: 'review', text: 'Review it.' }];
    const { target, app, backend } = await screen({ schedules: [schedule({ paused: true, prompt: 'review', text: null })] });
    app.prompts = prompts;
    flushSync();
    await press(byTestId(target, 'schedule-pause'));
    expect(backend.pauseSchedule).toHaveBeenCalledWith('s1', false);
    await press(byTestId(target, 'schedule-edit'));
    app.prompts = [...prompts];
    flushSync();
    expect(target.querySelector<HTMLSelectElement>('[data-testid="schedule-form"] select:not([data-testid="schedule-chat"])')?.value).toBe('review');
  });
});

describe('The form of a tool server', () => {
  it('is a program again when that is chosen back', async () => {
    const s = await started(snapshot());
    s.backend.mcpConfig.mockResolvedValue({ servers: [] });
    const { target } = render(ServersScreen, { app: s.app });
    await settle();
    await press(byTestId(target, 'server-add'));
    await press(byTestId(target, 'server-kind-http'));
    expect(absent(target, 'server-program')).toBe(true);
    await press(byTestId(target, 'server-kind-stdio'));
    expect(absent(target, 'server-program')).toBe(false);
  });
});

describe('Starting again after a failed start', () => {
  it('says what else went wrong, which can be put away', async () => {
    const s = await started(snapshot({ engine: { state: 'failed', kind: 'ports', message: 'No port was free.', detail: 'x' } as never, status: null }));
    const { target } = render(StartFailure, { app: s.app });
    s.backend.retryStart.mockRejectedValueOnce({ code: 'failed', message: 'It is still not possible.' });
    await press(byTestId(target, 'retry'));
    await press(buttonByText(target.querySelector('[role="alert"]') as Element, 'Dismiss'));
    expect(target.querySelector('[role="alert"]')).toBeNull();
    await press(byTestId(target, 'retry'));
    expect(target.querySelector('[role="alert"]')).toBeNull();
  });
});

describe('Home with a named pairing', () => {
  it('shows the name, the browser and the extension version', async () => {
    const paired = { name: 'Work', paired_at: 0, client: { browser: 'Brave', browser_version: '147', platform: 'Windows' } };
    const s = await started(snapshot({ history: [row()], scopes: [scope()], status: status({ paired_origin: 'chrome-extension://abcdefghijklmnopabcdefghijklmnop', connected: true, ext_version: '1.2.3', paired: paired as never }) }));
    const { target } = render(StatusScreen, { app: s.app, go: vi.fn() });
    await settle();
    expect(byTestId(target, 'status-paired-with').textContent).toContain('Work');
    expect(byTestId(target, 'connection-details').textContent).toContain('1.2.3');
    expect(byTestId(target, 'connection-details').textContent).toContain('Brave');
    expect(allByTestId(target, 'lately')).toHaveLength(1);
  });
});
