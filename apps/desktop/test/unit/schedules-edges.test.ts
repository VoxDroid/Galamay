// Scheduled messages: a save still under way while another one is opened,
// which chat the form starts on, chats and texts that are not all there, and
// that a failed action is said.
import { describe, expect, it } from 'vitest';
import SchedulesScreen from '../../src/screens/SchedulesScreen.svelte';
import type { ChatAccess, ScheduleInfo, Snapshot, Unattended } from '../../src/lib/types.ts';
import { allByTestId, byTestId, buttonByText, chatLabel, click, render, settle, snapshot, started } from './helpers.ts';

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

const state = (over: Partial<Unattended> = {}): Unattended => ({ schedules: [], away: [], told: true, update_extension: false, helpers: [], takes_told: false, ...over });

async function screen(value: Unattended, snap: Partial<Snapshot> = {}) {
  const s = await started(snapshot({ chat_access: [chat()], ...snap }));
  s.backend.unattended.mockResolvedValue(value);
  const shown = render(SchedulesScreen, { app: s.app });
  await settle();
  return { ...s, ...shown };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

function put(t: ParentNode, id: string, value: string): void {
  const el = byTestId<HTMLInputElement>(t, id);
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

const rows = (t: ParentNode): HTMLElement[] => allByTestId(t, 'schedule-row');
const inRow = (t: ParentNode, n: number, id: string): HTMLElement => byTestId(rows(t)[n] as HTMLElement, id);

const two = [schedule(), schedule({ id: 's2', name: 'Evening check' })];

describe('A save still under way', () => {
  it('lets no other message be opened, so that its answer is never taken for another one', async () => {
    const { backend, target } = await screen(state({ schedules: two }));
    let refuse: (e: unknown) => void = () => undefined;
    backend.saveSchedule.mockImplementationOnce(() => new Promise<string>((_done, no) => (refuse = no)));
    await press(inRow(target, 0, 'schedule-edit'));
    await press(byTestId(target, 'schedule-save'));
    expect((inRow(target, 1, 'schedule-edit') as HTMLButtonElement).disabled).toBe(true);
    refuse({ code: 'refused', message: 'The first one was not saved.' });
    await settle();
    expect(byTestId(target, 'schedules-error').textContent).toContain('The first one was not saved.');
    expect(byTestId<HTMLInputElement>(target, 'schedule-name').value).toBe(two[0]?.name);
    expect((inRow(target, 1, 'schedule-edit') as HTMLButtonElement).disabled).toBe(false);
  });
});

describe('The chat a new message starts on', () => {
  it('is one the list offers, also when a connected program is listed first', async () => {
    const program = chat({ chat: { chat: 'program:0123', site: 'program', site_name: 'Another program' } });
    const { target } = await screen(state(), { chat_access: [program, chat()] });
    await press(byTestId(target, 'schedule-add'));
    put(target, 'schedule-name', 'Morning');
    put(target, 'schedule-text', 'Run the tests.');
    await settle();
    expect(byTestId<HTMLButtonElement>(target, 'schedule-save').disabled).toBe(false);
  });

  it('is left to be chosen when no chat of a site is known, and nothing can be saved', async () => {
    const { target, backend } = await screen(state(), { chat_access: [chat({ chat: { chat: '', site: 'grok' } })] });
    await press(byTestId(target, 'schedule-add'));
    put(target, 'schedule-name', 'Morning');
    put(target, 'schedule-text', 'Run the tests.');
    await settle();
    expect(byTestId(target, 'schedule-chat').querySelectorAll('option')).toHaveLength(0);
    expect(byTestId<HTMLButtonElement>(target, 'schedule-save').disabled).toBe(true);
    expect(backend.saveSchedule).not.toHaveBeenCalled();
  });
});

describe('A message whose chat names no site, or that has no text', () => {
  it('is listed, opened and saved as it is', async () => {
    const bare = schedule({ id: 's3', text: null, chat: { chat: 'old-chat' } });
    const { target, backend } = await screen(state({ schedules: [bare] }), { chat_access: [chat({ chat: chatLabel({ site: null }) }), chat()] });
    expect(rows(target)).toHaveLength(1);
    await press(inRow(target, 0, 'schedule-edit'));
    expect(byTestId<HTMLTextAreaElement>(target, 'schedule-text').value).toBe('');
    put(target, 'schedule-text', 'Look again.');
    await press(byTestId(target, 'schedule-save'));
    expect(backend.saveSchedule).toHaveBeenCalledWith(expect.objectContaining({ id: 's3', site: '', chat: 'old-chat', text: 'Look again.' }));
  });
});

describe('An action on a listed message that does not work', () => {
  it('is said for running it, pausing it and removing it, and the list stays', async () => {
    const { target, backend } = await screen(state({ schedules: [schedule()] }));
    const fail = { code: 'refused', message: 'The chat is not open.' };
    backend.runScheduleNow.mockRejectedValueOnce(fail);
    await press(inRow(target, 0, 'schedule-run'));
    expect(byTestId(target, 'schedules-error').textContent).toContain('The chat is not open.');
    await press(buttonByText(byTestId(target, 'schedules-error'), 'Dismiss'));
    expect(absent(target, 'schedules-error')).toBe(true);

    backend.pauseSchedule.mockRejectedValueOnce(fail);
    await press(inRow(target, 0, 'schedule-pause'));
    expect(byTestId(target, 'schedules-error').textContent).toContain('The chat is not open.');

    backend.removeSchedule.mockRejectedValueOnce(fail);
    await press(inRow(target, 0, 'schedule-remove'));
    // The first press only asks, and takes the old failure with it or not: nothing is removed yet.
    expect(backend.removeSchedule).not.toHaveBeenCalled();
    await press(inRow(target, 0, 'schedule-remove'));
    expect(backend.removeSchedule).toHaveBeenCalledTimes(1);
    expect(byTestId(target, 'schedules-error').textContent).toContain('The chat is not open.');
    expect(rows(target)).toHaveLength(1);
    expect(inRow(target, 0, 'schedule-remove').textContent.trim()).toBe('Remove');
  });

  it('can be left without saving', async () => {
    const { target, backend } = await screen(state());
    await press(byTestId(target, 'schedule-add'));
    await press(byTestId(target, 'schedule-cancel'));
    expect(absent(target, 'schedule-form')).toBe(true);
    expect(backend.saveSchedule).not.toHaveBeenCalled();
  });
});

describe('The questions about "Remove"', () => {
  it('asks about one message at a time, so a press on another only asks too', async () => {
    const { target, backend } = await screen(state({ schedules: two }));
    await press(inRow(target, 0, 'schedule-remove'));
    await press(inRow(target, 1, 'schedule-remove'));
    expect(backend.removeSchedule).not.toHaveBeenCalled();
    expect(inRow(target, 0, 'schedule-remove').textContent.trim()).toBe('Remove');
  });
});
