// Scheduled messages and the word of ended processes: what the window shows,
// what it sends to the app, and that names and reasons are only ever shown.
import { describe, expect, it } from 'vitest';
import SchedulesScreen from '../../src/screens/SchedulesScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import { lastRunWords, scheduleWords } from '../../src/lib/text.ts';
import type { ChatAccess, ScheduleInfo, Unattended } from '../../src/lib/types.ts';
import { HOSTILE, allByTestId, byTestId, chatLabel, click, injected, render, settle, snapshot, started } from './helpers.ts';

const chat = (over: Partial<ChatAccess> = {}): ChatAccess => ({
  chat: chatLabel(),
  access: 'full',
  own: false,
  plan: false,
  open: true,
  ...over,
});

const schedule = (over: Partial<ScheduleInfo> = {}): ScheduleInfo => ({
  id: 's1',
  name: 'Morning check',
  text: 'Run the tests.',
  chat: chatLabel(),
  chat_open: true,
  when: { kind: 'days', days: [1, 2, 3, 4, 5, 6, 7], time: '09:00' },
  paused: false,
  failures: 0,
  ...over,
});

const state = (over: Partial<Unattended> = {}): Unattended => ({ schedules: [], away: [], told: false, update_extension: false, helpers: [], takes_told: false, ...over });

async function screen(value: Unattended) {
  const { app, backend } = await started(snapshot({ chat_access: [chat()] }));
  backend.unattended.mockResolvedValue(value);
  const { target } = render(SchedulesScreen, { app });
  await settle();
  return { app, backend, target };
}

function put(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

describe('when a message goes, in words', () => {
  it('names the days, the time and the hours', () => {
    expect(scheduleWords({ kind: 'days', days: [1, 2, 3, 4, 5, 6, 7], time: '09:00' })).toBe('Every day at 09:00');
    expect(scheduleWords({ kind: 'days', days: [5, 1], time: '17:30' })).toBe('Mon, Fri at 17:30');
    expect(scheduleWords({ kind: 'hours', hours: 1 })).toBe('Every hour');
    expect(scheduleWords({ kind: 'hours', hours: 6 })).toBe('Every 6 hours');
    expect(scheduleWords({ kind: 'once', at: '2027-01-04T09:00' })).toMatch(/^Once, .*2027/);
  });

  it('says what the last one did', () => {
    const now = new Date();
    expect(lastRunWords({ at: now.getTime(), result: 'missed', why: 'the chat is not open' }, now)).toMatch(/^Missed Today .*: the chat is not open\.$/);
    expect(lastRunWords({ at: now.getTime(), result: 'sent' }, now)).toMatch(/^Sent Today .*\.$/);
  });
});

describe('Scheduled messages', () => {
  it('says what chat sites make of it before the first one is saved, and saves what was typed', async () => {
    const { backend, target } = await screen(state());
    expect(byTestId(target, 'schedules-empty')).toBeTruthy();
    click(byTestId(target, 'schedule-add'));
    await settle();
    expect(byTestId(target, 'schedules-sites').textContent).toContain('do not allow automatic use');
    const save = byTestId<HTMLButtonElement>(target, 'schedule-save');
    expect(save.disabled).toBe(true);
    put(byTestId<HTMLInputElement>(target, 'schedule-name'), '  Morning  ');
    put(byTestId<HTMLTextAreaElement>(target, 'schedule-text'), 'Run the tests.\nSay what failed.\n');
    click(byTestId(target, 'schedule-day-6'));
    click(byTestId(target, 'schedule-day-7'));
    await settle();
    expect(save.disabled).toBe(false);
    click(save);
    await settle();
    const label = chatLabel();
    expect(backend.saveSchedule).toHaveBeenCalledWith({
      id: null,
      name: 'Morning',
      text: 'Run the tests.\nSay what failed.',
      prompt: null,
      site: label.site,
      chat: label.chat,
      when: { kind: 'days', days: [1, 2, 3, 4, 5], time: '09:00' },
    });
    expect(target.querySelector('[data-testid="schedule-form"]')).toBeNull();
  });

  it('keeps the form and shows why when the engine refuses', async () => {
    const { backend, target } = await screen(state({ told: true }));
    click(byTestId(target, 'schedule-add'));
    await settle();
    expect(target.querySelector('[data-testid="schedules-sites"]')).toBeNull();
    put(byTestId<HTMLInputElement>(target, 'schedule-name'), 'x');
    put(byTestId<HTMLTextAreaElement>(target, 'schedule-text'), 'y');
    click(byTestId(target, 'schedule-hours'));
    await settle();
    put(byTestId<HTMLInputElement>(target, 'schedule-every'), '25');
    await settle();
    expect(byTestId<HTMLButtonElement>(target, 'schedule-save').disabled).toBe(true);
    put(byTestId<HTMLInputElement>(target, 'schedule-every'), '3');
    await settle();
    backend.saveSchedule.mockRejectedValueOnce({ code: 'failed', message: 'Not saved: there are 20 schedules already.' });
    click(byTestId(target, 'schedule-save'));
    await settle();
    expect(byTestId(target, 'schedules-error').textContent).toContain('20 schedules');
    expect(byTestId(target, 'schedule-form')).toBeTruthy();
  });

  it('lists each with its next time and last result, and sends one choice each', async () => {
    const hostile = schedule({
      id: 's2',
      name: HOSTILE.html,
      text: HOSTILE.html,
      chat: chatLabel({ title: HOSTILE.html }),
      chat_open: false,
      paused: true,
      failures: 3,
      waiting: null,
      last: { at: Date.now(), result: 'failed', why: HOSTILE.html },
    });
    const { backend, target } = await screen(state({ schedules: [schedule({ next: Date.now() + 3_600_000, waiting: 'the AI was still writing in the chat' }), hostile] }));
    const rows = allByTestId(target, 'schedule-row');
    expect(rows).toHaveLength(2);
    const [first, second] = rows as [HTMLElement, HTMLElement];
    expect(byTestId(first, 'schedule-when').textContent).toContain('next ');
    expect(byTestId(first, 'schedule-waiting').textContent).toContain('still writing');
    expect(byTestId(second, 'schedule-paused').textContent).toContain('three');
    expect(byTestId(second, 'schedule-closed')).toBeTruthy();
    expect(injected(target)).toEqual([]);

    click(byTestId(first, 'schedule-run'));
    await settle();
    expect(backend.runScheduleNow).toHaveBeenCalledWith('s1');
    click(byTestId(second, 'schedule-pause'));
    await settle();
    expect(backend.pauseSchedule).toHaveBeenCalledWith('s2', false);
    click(byTestId(first, 'schedule-remove'));
    await settle();
    expect(backend.removeSchedule).not.toHaveBeenCalled();
    click(byTestId(first, 'schedule-remove'));
    await settle();
    expect(backend.removeSchedule).toHaveBeenCalledWith('s1');
    backend.runScheduleNow.mockRejectedValueOnce({ code: 'failed', message: 'Not sent: the chat is not open.' });
    click(byTestId(first, 'schedule-run'));
    await settle();
    expect(byTestId(target, 'schedules-error').textContent).toContain('the chat is not open');
  });

  it('reads the list again when the engine says it changed, and says what was not sent', async () => {
    const { app, backend } = await screen(state());
    const before = backend.unattended.mock.calls.length;
    backend.emit({ kind: 'engine', event: { event: 'unattended_changed' } });
    backend.emit({ kind: 'engine', event: { event: 'unattended_notice', what: 'The scheduled message "x" was missed: the chat is not open.' } });
    await settle();
    expect(backend.unattended.mock.calls.length).toBe(before + 1);
    expect(app.notices.map((n) => n.text)).toContain('The scheduled message "x" was missed: the chat is not open.');
    backend.emit({ kind: 'show_schedules' });
    expect(app.screen).toBe('schedules');
  });
});

describe('an extension too old for the messages Galamay sends by itself', () => {
  it('is said on the schedules screen and by the chat switch that needs it', async () => {
    const id = chatLabel().chat;
    const old = await screen(state({ update_extension: true }));
    expect(byTestId(old.target, 'schedules-update-extension').textContent).toContain('Update the Galamay extension');
    const fine = await screen(state());
    expect(fine.target.querySelector('[data-testid="schedules-update-extension"]')).toBeNull();

    const { app, backend: fake } = await started(snapshot({ chat_access: [chat()] }));
    fake.unattended.mockResolvedValue(state({ update_extension: true, away: [{ chat: id, resting: false }] }));
    const { target } = render(StatusScreen, { app, go: () => undefined });
    await settle();
    expect(byTestId(target, 'chat-away-note').textContent).toContain('Update the Galamay extension');
  });
});

describe('a program connected to the tool server', () => {
  it('has no chat to send into, so it is not offered', async () => {
    const program = chat({ chat: { chat: 'program:0123', site: 'program', site_name: 'Another program' } });
    const { app, backend } = await started(snapshot({ chat_access: [chat(), program] }));
    backend.unattended.mockResolvedValue(state({ told: true }));
    const { target } = render(SchedulesScreen, { app });
    await settle();
    click(byTestId(target, 'schedule-add'));
    await settle();
    expect(byTestId(target, 'schedule-form').textContent).not.toContain('Another program');
  });
});

describe('each chat, on Home: word of ended processes', () => {
  it('is off unless the user switched it on, and says when it rests', async () => {
    const { app, backend: fake } = await started(snapshot({ chat_access: [chat()] }));
    const id = chatLabel().chat;
    fake.unattended.mockResolvedValue(state());
    const { target } = render(StatusScreen, { app, go: () => undefined });
    await settle();
    const box = byTestId<HTMLInputElement>(target, 'chat-away');
    expect(box.checked).toBe(false);
    fake.unattended.mockResolvedValue(state({ away: [{ chat: id, resting: false }] }));
    click(box);
    await settle();
    expect(fake.setAwayUpdates).toHaveBeenCalledWith(id, true);
    expect(box.checked).toBe(true);
    expect(byTestId(target, 'chat-away-note').textContent).toContain('at most 5');
    fake.unattended.mockResolvedValue(state({ away: [{ chat: id, resting: true }] }));
    fake.emit({ kind: 'engine', event: { event: 'unattended_changed' } });
    await settle();
    expect(byTestId(target, 'chat-away-note').textContent).toContain('5 in a row');
  });
});
