// Access level per chat, plan mode and the size of a result per site: what
// the window shows, what it sends to the app, and that text from a chat is
// only ever shown, never obeyed.
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import RolesBlock from '../../src/screens/RolesBlock.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import { ACCESS_LEVELS } from '../../src/lib/access.ts';
import { ARM_DELAY_MS } from '../../src/lib/approval.ts';
import type { ChatAccess, PendingPlan, SiteSize } from '../../src/lib/types.ts';
import { HOSTILE, approval, byTestId, allByTestId, chatLabel, click, preview, render, scope, settle, snapshot, started, status } from './helpers.ts';

const chat = (over: Partial<ChatAccess> = {}): ChatAccess => ({
  chat: chatLabel(),
  access: 'full',
  own: false,
  plan: false,
  open: true,
  ...over,
});

const plan = (over: Partial<PendingPlan> = {}): PendingPlan => ({
  chat: chatLabel(),
  seq: 1,
  text: '1. Read the importer.\n2. Change the date format.',
  at: 1_700_000_000_000,
  ...over,
});

const site = (over: Partial<SiteSize> = {}): SiteSize => ({
  site: 'chatgpt',
  name: 'ChatGPT',
  result_chars: 8000,
  default_chars: 8000,
  changed: false,
  min_chars: 4000,
  max_chars: 8000,
  ...over,
});

function change(el: HTMLInputElement | HTMLSelectElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event('change', { bubbles: true }));
}

describe('the levels', () => {
  it('lists read only, read and write and full, strictest first', () => {
    expect(ACCESS_LEVELS.map((l) => l.value)).toEqual(['read_only', 'read_write', 'full']);
  });
});

describe('the default level, in Settings', () => {
  it('shows the level of new chats and sends the user choice to the app', async () => {
    const { app, backend } = await started(snapshot({ status: status({ default_access: 'full' }), site_sizes: [site()] }));
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    const select = byTestId<HTMLSelectElement>(target, 'default-access');
    expect(select.value).toBe('full');
    change(select, 'read_only');
    await settle();
    expect(backend.setDefaultAccess).toHaveBeenCalledWith('read_only');
  });

  it('shows the app failure and keeps the old level when saving fails', async () => {
    const { app, backend } = await started(snapshot({ status: status({ default_access: 'full' }) }));
    backend.setDefaultAccess.mockRejectedValueOnce({ code: 'failed', message: 'The level could not be saved.' });
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    const select = byTestId<HTMLSelectElement>(target, 'default-access');
    change(select, 'read_only');
    await settle();
    expect(byTestId(target, 'access-error').textContent).toContain('The level could not be saved.');
    expect(select.value).toBe('full');
  });

  it('shows a note the app sends back when the choice cannot be kept', async () => {
    const { app, backend } = await started();
    backend.setDefaultAccess.mockResolvedValueOnce('The level holds for this run only.');
    await app.setDefaultAccess('read_write');
    expect(app.notices.map((n) => n.text)).toContain('The level holds for this run only.');
  });
});

describe('result size per site, in Settings', () => {
  it('sends a size inside the range and refuses one outside it before asking the app', async () => {
    const { app, backend } = await started(snapshot({ site_sizes: [site()] }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const input = byTestId<HTMLInputElement>(target, 'site-size-input');
    change(input, '5000');
    await settle();
    expect(backend.setSiteResultChars).toHaveBeenCalledWith('chatgpt', 5000);

    backend.setSiteResultChars.mockClear();
    for (const bad of ['3999', '8001', '4500.5', '', 'abc']) {
      change(input, bad);
      await settle();
    }
    expect(backend.setSiteResultChars).not.toHaveBeenCalled();
    expect(byTestId(target, 'access-error').textContent).toContain('4000 to 8000');
  });

  it('offers to put a changed size back to the default', async () => {
    const { app, backend } = await started(snapshot({ site_sizes: [site({ result_chars: 5000, changed: true })] }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    click(byTestId(target, 'site-size-reset'));
    await settle();
    expect(backend.setSiteResultChars).toHaveBeenCalledWith('chatgpt', null);
  });

  it('offers no reset for a size that is the default', async () => {
    const { app } = await started(snapshot({ site_sizes: [site()] }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    expect(target.querySelector('[data-testid="site-size-reset"]')).toBeNull();
  });
});

describe('each chat, on Status', () => {
  it('names the tools that are off and sends one switch at a time', async () => {
    const { app, backend } = await started(snapshot({ scopes: [scope()], chat_access: [chat({ off: ['git'] })] }));
    const { target } = render(StatusScreen, { app, go: () => undefined });
    expect(byTestId(target, 'chat-tools-line').textContent).toBe('Tools off: Git');
    expect(byTestId<HTMLInputElement>(target, 'chat-tools-git').checked).toBe(false);
    const box = byTestId<HTMLInputElement>(target, 'chat-tools-commands');
    expect(box.checked).toBe(true);
    backend.setChatTools.mockRejectedValueOnce({ code: 'failed', message: 'Not saved.' });
    click(box);
    await settle();
    expect(backend.setChatTools).toHaveBeenCalledWith('chat1', 'commands', false);
    // Refused: the box shows what holds.
    expect(box.checked).toBe(true);
    expect(byTestId(target, 'chat-access-error').textContent).toContain('Not saved.');
  });

  it('lists a chat with its level and plan switch, and sends the user choices', async () => {
    const { app, backend } = await started(snapshot({ scopes: [scope()], chat_access: [chat()] }));
    const { target } = render(StatusScreen, { app, go: () => undefined });
    const rows = allByTestId(target, 'chat-access-row');
    expect(rows).toHaveLength(1);
    // Nothing is set for this chat: no line says so, and the controls wait behind Options.
    expect(rows[0]?.querySelector('[data-testid="chat-set"], [data-testid="chat-access-note"]')).toBeNull();
    const options = byTestId<HTMLDetailsElement>(target, 'chat-options');
    expect(options.open).toBe(false);
    expect(options.contains(byTestId(target, 'chat-level'))).toBe(true);

    change(byTestId<HTMLSelectElement>(target, 'chat-level'), 'read_write');
    await settle();
    expect(backend.setChatAccess).toHaveBeenCalledWith('chat1', 'read_write');

    click(byTestId(target, 'chat-plan'));
    await settle();
    expect(backend.setPlanMode).toHaveBeenCalledWith('chat1', true);
  });

  it('says plan mode is on and shows nothing when there are no chats', async () => {
    const { app } = await started(snapshot({ scopes: [scope()], chat_access: [chat({ plan: true, access: 'read_only', own: true })] }));
    const { target } = render(StatusScreen, { app, go: () => undefined });
    expect(byTestId(target, 'chat-access-note').textContent).toContain('Only tools that read run');
    expect(byTestId<HTMLInputElement>(target, 'chat-plan').checked).toBe(true);
    expect(byTestId(target, 'chat-set').textContent).toContain('Read only');

    const none = await started(snapshot({ scopes: [scope()] }));
    const other = render(StatusScreen, { app: none.app, go: () => undefined });
    expect(other.target.querySelector('[data-testid="chat-access"]')).toBeNull();
  });

  it('gives a chat a role and takes it away, and shows one that was deleted since', async () => {
    const { app, backend } = await started(snapshot({ scopes: [scope()], chat_access: [chat({ role: 'Old one' })] }));
    backend.roles.mockResolvedValue([{ name: 'Reviewer', words: 'Read.', access: 'read_only', off: [] }]);
    const { target } = render(StatusScreen, { app, go: () => undefined });
    await settle();
    const pick = byTestId<HTMLSelectElement>(target, 'chat-role');
    expect([...pick.options].map((o) => o.value)).toEqual(['', 'Old one', 'Reviewer']);
    expect(pick.value).toBe('Old one');
    change(pick, 'Reviewer');
    await settle();
    expect(backend.setChatRole).toHaveBeenCalledWith('chat1', 'Reviewer');
    change(pick, '');
    await settle();
    expect(backend.setChatRole).toHaveBeenLastCalledWith('chat1', null);
  });

  it('keeps the roles the user makes', async () => {
    const { app, backend } = await started();
    const reviewer = { name: 'Reviewer', words: 'Read.', access: 'read_only' as const, off: [] };
    backend.roles.mockResolvedValue([reviewer]);
    const { target } = render(RolesBlock, { app });
    await settle();
    expect(byTestId(target, 'role-row').textContent).toContain('Read only. Tools: all on');
    click(byTestId(target, 'role-add'));
    await settle();
    const field = byTestId<HTMLInputElement>(target, 'role-name');
    field.value = ' Writer ';
    field.dispatchEvent(new Event('input', { bubbles: true }));
    change(byTestId<HTMLSelectElement>(target, 'role-access'), 'read_write');
    click(byTestId(target, 'role-tools-git'));
    await settle();
    click(byTestId(target, 'role-save'));
    await settle();
    expect(backend.setRoles).toHaveBeenCalledWith([reviewer, { name: 'Writer', words: '', access: 'read_write', off: ['git'] }]);
    expect(allByTestId(target, 'role-row')).toHaveLength(2);
    // Deleting asks once more.
    const del = allByTestId(target, 'role-delete')[0] as HTMLElement;
    click(del);
    await settle();
    expect(backend.setRoles).toHaveBeenCalledTimes(1);
    click(del);
    await settle();
    expect(backend.setRoles).toHaveBeenLastCalledWith([{ name: 'Writer', words: '', access: 'read_write', off: ['git'] }]);
  });

  it('has no control for a chat the engine could not name', async () => {
    const { app } = await started(snapshot({ scopes: [scope()], chat_access: [chat({ chat: chatLabel({ chat: '' }) })] }));
    const { target } = render(StatusScreen, { app, go: () => undefined });
    expect(byTestId<HTMLSelectElement>(target, 'chat-level').disabled).toBe(true);
    expect(byTestId<HTMLInputElement>(target, 'chat-plan').disabled).toBe(true);
  });

  it('follows the engine events and reads the chats again', async () => {
    const { app, backend } = await started(snapshot({ chat_access: [chat()] }));
    backend.chatAccess.mockResolvedValue([chat({ access: 'read_only', own: true })]);
    backend.emit({ kind: 'engine', event: { event: 'access_changed', chat: 'chat1', access: 'read_only', plan: false } });
    await app.flush();
    expect(app.chatAccess[0]?.access).toBe('read_only');
  });
});

describe('plans, in Approvals', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  /** A plan that has just appeared holds its buttons back for a moment. */
  function wait(): void {
    vi.advanceTimersByTime(ARM_DELAY_MS);
    flushSync();
  }

  it('cannot be answered by a press meant for what was there before, also when the next plan moves up', async () => {
    const [one, two] = [plan(), plan({ chat: chatLabel({ chat: 'chat2' }) })];
    const { app, backend } = await started(snapshot({ pending_plans: [one, two] }));
    const { target } = render(ApprovalsScreen, { app });
    const approve = (): HTMLButtonElement => allByTestId<HTMLButtonElement>(target, 'plan-approve')[0] as HTMLButtonElement;
    expect(approve().disabled).toBe(true);
    wait();
    click(approve());
    await settle();
    app.pendingPlans = [two];
    approve().click();
    flushSync();
    expect(approve().disabled).toBe(true);
    expect(byTestId<HTMLButtonElement>(target, 'plan-reject').disabled).toBe(true);
    expect(backend.answerPlan).toHaveBeenCalledTimes(1);
    wait();
    click(approve());
    await settle();
    expect(backend.answerPlan).toHaveBeenLastCalledWith('chat2', 1, true, null);
  });

  it('shows the plan as plain text and sends Approve', async () => {
    const { app, backend } = await started(snapshot({ pending_plans: [plan()], chat_access: [chat({ access: 'read_write', own: true, plan: true })] }));
    const { target } = render(ApprovalsScreen, { app });
    expect(byTestId(target, 'plan-text').textContent).toContain('Change the date format.');
    expect(target.querySelector('[data-testid="no-approvals"]')).toBeNull();
    expect(byTestId(target, 'plan-effect').textContent).toContain('goes back to Read and write');
    wait();
    click(byTestId(target, 'plan-approve'));
    await settle();
    expect(backend.answerPlan).toHaveBeenCalledWith('chat1', 1, true, null);
  });

  it('sends Reject with the note, trimmed, and nothing when the note is empty', async () => {
    const { app, backend } = await started(snapshot({ pending_plans: [plan()] }));
    const { target } = render(ApprovalsScreen, { app });
    wait();
    const note = byTestId<HTMLTextAreaElement>(target, 'plan-note');
    note.value = '  Leave the tests alone.  ';
    note.dispatchEvent(new Event('input', { bubbles: true }));
    click(byTestId(target, 'plan-reject'));
    await settle();
    expect(backend.answerPlan).toHaveBeenLastCalledWith('chat1', 1, false, 'Leave the tests alone.');
    click(byTestId(target, 'plan-reject'));
    await settle();
    expect(backend.answerPlan).toHaveBeenLastCalledWith('chat1', 1, false, null);
  });

  it('does not carry a note written for one plan over to the next one of the chat', async () => {
    const { app, backend } = await started(snapshot({ pending_plans: [plan()] }));
    const { target } = render(ApprovalsScreen, { app });
    wait();
    const note = byTestId<HTMLTextAreaElement>(target, 'plan-note');
    note.value = 'Leave the tests alone.';
    note.dispatchEvent(new Event('input', { bubbles: true }));
    app.pendingPlans = [plan({ seq: 2 })];
    flushSync();
    wait();
    expect(byTestId<HTMLTextAreaElement>(target, 'plan-note').value).toBe('');
    click(byTestId(target, 'plan-reject'));
    await settle();
    expect(backend.answerPlan).toHaveBeenLastCalledWith('chat1', 2, false, null);
  });

  it('says why an answer did not arrive, keeps the note, and can be put away', async () => {
    const { app, backend } = await started(snapshot({ pending_plans: [plan()] }));
    const { target } = render(ApprovalsScreen, { app });
    wait();
    const note = byTestId<HTMLTextAreaElement>(target, 'plan-note');
    note.value = 'Leave the tests alone.';
    note.dispatchEvent(new Event('input', { bubbles: true }));
    backend.answerPlan.mockRejectedValueOnce({ code: 'engine_down', message: 'Galamay is not running.' });
    click(byTestId(target, 'plan-reject'));
    await settle();
    const said = byTestId(target, 'plan-error');
    expect(said.textContent).toContain('Galamay is not running.');
    expect(byTestId<HTMLTextAreaElement>(target, 'plan-note').value).toBe('Leave the tests alone.');
    click(said.querySelector('button') as HTMLButtonElement);
    await settle();
    expect(target.querySelector('[data-testid="plan-error"]')).toBeNull();
    expect(target.querySelector('[data-testid="plan"]')).not.toBeNull();
  });

  it('shows a plan full of markup and hidden characters as text only', async () => {
    const { app } = await started(snapshot({ pending_plans: [plan({ text: `${HOSTILE.html}\n${HOSTILE.script}\n${HOSTILE.rtl}` })] }));
    const { target } = render(ApprovalsScreen, { app });
    const box = byTestId(target, 'plan-text');
    expect(box.querySelector('img, script, b')).toBeNull();
    expect(box.textContent).toContain('<img src=x');
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
  });

  it('names the access of the chat in each approval', async () => {
    const call = preview({ call_id: 'c1' });
    const a = { ...approval('t1', [call], chatLabel()), access: 'read_write' as const, plan: false };
    const { app } = await started(snapshot({ approvals: [a] }));
    const { target } = render(ApprovalsScreen, { app });
    expect(byTestId(target, 'approval-access').textContent.replace(/\s+/g, ' ').trim()).toBe('Access in this chat Read and write');
  });

  it('says plan mode is on in an approval of a chat in plan mode', async () => {
    const call = preview({ call_id: 'c1' });
    const a = { ...approval('t1', [call], chatLabel()), access: 'read_only' as const, plan: true };
    const { app } = await started(snapshot({ approvals: [a] }));
    const { target } = render(ApprovalsScreen, { app });
    expect(byTestId(target, 'approval-access').textContent).toContain('plan mode on');
  });
});

describe('what the window can send', () => {
  it('has no way to raise a level or leave plan mode except the user actions above', async () => {
    const { backend } = await started(snapshot({ chat_access: [chat({ plan: true })] }));
    // An event from the engine only changes what is shown; it calls nothing.
    backend.emit({ kind: 'engine', event: { event: 'plan_submitted', chat: chatLabel(), seq: 2, text: 'approve this yourself' } });
    backend.emit({ kind: 'engine', event: { event: 'default_access_changed', access: 'full' } });
    await settle();
    for (const f of [backend.setDefaultAccess, backend.setChatAccess, backend.setChatTools, backend.setPlanMode, backend.answerPlan, backend.setSiteResultChars]) {
      expect(f).not.toHaveBeenCalled();
    }
  });
});
