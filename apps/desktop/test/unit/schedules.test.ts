// Scheduled messages and the word of ended processes: what the window shows,
// what it sends to the app, and that names and reasons are only ever shown.
import { describe, expect, it } from 'vitest';
import SchedulesScreen from '../../src/screens/SchedulesScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import { lastRunWords, scheduleWords } from '../../src/lib/text.ts';
import type { ChatAccess, ScheduleInfo, Unattended } from '../../src/lib/types.ts';
import { HOSTILE, allByTestId, buttonByText, byTestId, chatLabel, click, injected, render, scope, settle, snapshot, started } from './helpers.ts';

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

    const { app, backend: fake } = await started(snapshot({ scopes: [scope()], chat_access: [chat()] }));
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
    const { app, backend: fake } = await started(snapshot({ scopes: [scope()], chat_access: [chat()] }));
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

describe('the form of a scheduled message', () => {
  const chats = [
    chat({ chat: chatLabel({ chat: 'closed', title: 'Closed one' }), open: false }),
    chat({ chat: chatLabel({ chat: 'open', title: 'Open one' }) }),
    chat({ chat: chatLabel({ chat: '', title: 'Unknown' }) }),
    chat({ chat: chatLabel({ chat: 'prog', site: 'program', site_name: 'Editor' }) }),
  ];
  const value = (t: ParentNode, id: string): HTMLInputElement => byTestId<HTMLInputElement>(t, id);
  const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
  const gone = { code: 'failed', message: 'Not saved.' };

  async function form(value_: Unattended, list: ChatAccess[] = chats) {
    const { app, backend } = await started(snapshot({ chat_access: list }));
    backend.unattended.mockResolvedValue(value_);
    backend.prompts.mockResolvedValue([{ name: 'report', text: 'Write the report.' }]);
    const { target } = render(SchedulesScreen, { app });
    await settle();
    return { app, backend, target };
  }
  const press = async (target: HTMLElement, id: string): Promise<void> => {
    await settle();
    click(byTestId(target, id));
    await settle();
  };
  const choose = async (target: HTMLElement, id: string, to: string): Promise<void> => {
    const el = byTestId<HTMLSelectElement>(target, id);
    el.value = to;
    el.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
  };

  it('starts on an open chat of a site, every day at nine, with the name to type first', async () => {
    const { target } = await form(state());
    await press(target, 'schedule-add');
    const pick = byTestId<HTMLSelectElement>(target, 'schedule-chat');
    // A chat without an id and a program's connection cannot be sent to.
    expect([...pick.options].map((o) => o.textContent)).toEqual(['Grok: Closed one', 'Grok: Open one']);
    expect(pick.selectedOptions[0]?.textContent).toBe('Grok: Open one');
    expect(value(target, 'schedule-time').value).toBe('09:00');
    expect(document.activeElement).toBe(value(target, 'schedule-name'));
    await press(target, 'schedule-cancel');
    expect(absent(target, 'schedule-form')).toBe(true);
  });

  it('takes a closed chat when none is open, and offers nothing without a chat', async () => {
    const { target } = await form(state(), [chats[0] as ChatAccess]);
    await press(target, 'schedule-add');
    expect(byTestId<HTMLSelectElement>(target, 'schedule-chat').selectedOptions[0]?.textContent).toBe('Grok: Closed one');
    document.body.replaceChildren();

    const none = await form(state(), []);
    expect(byTestId(none.target, 'schedules-no-chat').textContent).not.toBe('');
    expect(byTestId<HTMLButtonElement>(none.target, 'schedule-add').disabled).toBe(true);
    document.body.replaceChildren();

    // With only a chat nothing can be sent into, the form cannot be saved.
    const only = await form(state(), [chats[2] as ChatAccess]);
    await press(only.target, 'schedule-add');
    put(byTestId<HTMLInputElement>(only.target, 'schedule-name'), 'x');
    put(byTestId<HTMLTextAreaElement>(only.target, 'schedule-text'), 'y');
    await settle();
    expect(byTestId<HTMLButtonElement>(only.target, 'schedule-save').disabled).toBe(true);
  });

  it('sends once at a time, or every few hours, with a saved prompt in place of a text', async () => {
    const { backend, target } = await form(state({ told: true }));
    await press(target, 'schedule-add');
    put(byTestId<HTMLInputElement>(target, 'schedule-name'), 'Report');
    await press(target, 'schedule-source-prompt');
    const save = byTestId<HTMLButtonElement>(target, 'schedule-save');
    expect(save.disabled).toBe(true);
    await choose(target, 'schedule-prompt', 'report');
    await press(target, 'schedule-once');
    // No time yet, nothing to save.
    expect(save.disabled).toBe(true);
    put(byTestId<HTMLInputElement>(target, 'schedule-at'), '2027-03-01T08:15');
    await press(target, 'schedule-save');
    expect(backend.saveSchedule).toHaveBeenLastCalledWith(
      expect.objectContaining({ text: null, prompt: 'report', when: { kind: 'once', at: '2027-03-01T08:15' } }),
    );

    await press(target, 'schedule-add');
    put(byTestId<HTMLInputElement>(target, 'schedule-name'), 'Often');
    put(byTestId<HTMLTextAreaElement>(target, 'schedule-text'), 'a\r\nb  ');
    await press(target, 'schedule-hours');
    await press(target, 'schedule-save');
    expect(backend.saveSchedule).toHaveBeenLastCalledWith(expect.objectContaining({ text: 'a\nb', prompt: null, when: { kind: 'hours', hours: 4 } }));
  });

  it('cannot be saved with no day, and keeps the days in order', async () => {
    const { backend, target } = await form(state({ told: true }));
    await press(target, 'schedule-add');
    put(byTestId<HTMLInputElement>(target, 'schedule-name'), 'x');
    put(byTestId<HTMLTextAreaElement>(target, 'schedule-text'), 'y');
    for (let d = 1; d <= 7; d++) await press(target, `schedule-day-${String(d)}`);
    expect(byTestId<HTMLButtonElement>(target, 'schedule-save').disabled).toBe(true);
    await press(target, 'schedule-day-5');
    await press(target, 'schedule-day-2');
    put(byTestId<HTMLInputElement>(target, 'schedule-time'), '22:45');
    await press(target, 'schedule-save');
    expect(backend.saveSchedule).toHaveBeenLastCalledWith(expect.objectContaining({ when: { kind: 'days', days: [2, 5], time: '22:45' } }));
  });

  it('opens a saved one as it is, its chat too when that is closed by now, and saves under its id', async () => {
    const away = chatLabel({ chat: 'elsewhere', title: 'Gone chat' });
    const list = [
      schedule({ id: 'a', chat: away, when: { kind: 'once', at: '2027-05-05T05:05' }, text: null, prompt: 'report' }),
      schedule({ id: 'b', chat: chatLabel({ chat: 'open', title: 'Open one' }), when: { kind: 'hours', hours: 7 } }),
      schedule({ id: 'c', when: { kind: 'days', days: [3], time: '11:11' } }),
    ];
    const { backend, target } = await form(state({ schedules: list, told: true }));
    const edit = async (i: number): Promise<void> => {
      await settle();
      click(allByTestId(target, 'schedule-edit')[i] as Element);
      await settle();
    };
    await edit(0);
    expect(byTestId<HTMLSelectElement>(target, 'schedule-chat').selectedOptions[0]?.textContent).toBe('Grok: Gone chat');
    expect(byTestId<HTMLInputElement>(target, 'schedule-source-prompt').checked).toBe(true);
    expect(byTestId<HTMLSelectElement>(target, 'schedule-prompt').value).toBe('report');
    expect(value(target, 'schedule-at').value).toBe('2027-05-05T05:05');
    await press(target, 'schedule-save');
    expect(backend.saveSchedule).toHaveBeenLastCalledWith({
      id: 'a',
      name: 'Morning check',
      text: null,
      prompt: 'report',
      site: 'grok',
      chat: 'elsewhere',
      when: { kind: 'once', at: '2027-05-05T05:05' },
    });

    await edit(1);
    expect(value(target, 'schedule-every').value).toBe('7');
    expect(byTestId<HTMLTextAreaElement>(target, 'schedule-text').value).toBe('Run the tests.');
    await edit(2);
    expect(value(target, 'schedule-time').value).toBe('11:11');
    expect(byTestId<HTMLInputElement>(target, 'schedule-day-3').checked).toBe(true);
    expect(byTestId<HTMLInputElement>(target, 'schedule-day-1').checked).toBe(false);
  });

  it('is closed when the one it changes is removed', async () => {
    const { backend, target } = await form(state({ schedules: [schedule()] }));
    await press(target, 'schedule-edit');
    await press(target, 'schedule-remove');
    expect(absent(target, 'schedule-form')).toBe(false);
    await press(target, 'schedule-remove');
    expect(backend.removeSchedule).toHaveBeenCalledWith('s1');
    expect(absent(target, 'schedule-form')).toBe(true);
  });

  it('sends nowhere when its chat left the list as Save was pressed', async () => {
    const { app, backend, target } = await form(state({ told: true }));
    await press(target, 'schedule-add');
    put(byTestId<HTMLInputElement>(target, 'schedule-name'), 'x');
    put(byTestId<HTMLTextAreaElement>(target, 'schedule-text'), 'y');
    await settle();
    const save = byTestId<HTMLButtonElement>(target, 'schedule-save');
    app.chatAccess = [];
    save.click();
    await settle();
    expect(backend.saveSchedule).not.toHaveBeenCalled();
  });

  it('says that a prompt it sends is gone, and why the list could not be read', async () => {
    const { target } = await form(state({ schedules: [schedule({ text: null, prompt: 'vanished', paused: true, failures: 0 })] }));
    const row_ = byTestId(target, 'schedule-row');
    expect(row_.textContent).toContain('/vanished');
    expect(row_.textContent).toContain('"vanished" is not among your saved prompts any more.');
    expect(byTestId(row_, 'schedule-paused').textContent).not.toContain('three');
    expect(absent(row_, 'schedule-closed')).toBe(true);
    document.body.replaceChildren();

    const { app, backend } = await started(snapshot());
    backend.unattended.mockRejectedValue(gone);
    backend.prompts.mockRejectedValue(gone);
    const failed = render(SchedulesScreen, { app });
    await settle();
    expect(byTestId(failed.target, 'schedules-load-error').textContent).toContain('Not saved.');
    // Nothing is claimed about a list that was not read.
    expect(absent(failed.target, 'schedules-empty')).toBe(true);
    expect(byTestId<HTMLButtonElement>(failed.target, 'schedule-add').disabled).toBe(true);
  });

  it('has no prompt to offer when none is saved, and closes a failure', async () => {
    const { app, backend } = await started(snapshot({ chat_access: chats }));
    backend.unattended.mockResolvedValue(state({ schedules: [schedule({ text: null })] }));
    const { target } = render(SchedulesScreen, { app });
    await settle();
    await press(target, 'schedule-add');
    await press(target, 'schedule-source-prompt');
    const pick = byTestId<HTMLSelectElement>(target, 'schedule-prompt');
    expect([...pick.options].map((o) => [o.disabled, o.value])).toEqual([[true, '']]);
    backend.pauseSchedule.mockRejectedValueOnce(gone);
    await press(target, 'schedule-pause');
    click(buttonByText(byTestId(target, 'schedules-error'), 'Dismiss'));
    expect(absent(target, 'schedules-error')).toBe(true);
  });
});
