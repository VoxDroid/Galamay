// Work for a second chat: the two switches on Home, what is said about a chat
// that was asked, and the approval of a question.
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import { ARM_DELAY_MS } from '../../src/lib/approval.ts';
import type { ChatAccess, Unattended } from '../../src/lib/types.ts';
import { HOSTILE, allByTestId, approval, byTestId, chatLabel, click, injected, preview, render, row, scope, settle, snapshot, started } from './helpers.ts';
import { showAll } from './setup.ts';

const chat = (over: Partial<ChatAccess> = {}): ChatAccess => ({
  chat: chatLabel(),
  access: 'full',
  own: false,
  plan: false,
  open: true,
  ...over,
});

const state = (over: Partial<Unattended> = {}): Unattended => ({ schedules: [], away: [], told: false, update_extension: false, helpers: [], takes_told: false, ...over });

describe('Home: the switches for work between chats', () => {
  it('are off, send what the user chose, and say once where the text goes', async () => {
    const { app, backend } = await started(snapshot({ scopes: [scope()], chat_access: [chat()] }));
    const id = chatLabel().chat;
    backend.unattended.mockResolvedValue(state());
    const { target } = render(StatusScreen, { app, go: () => undefined });
    await settle();
    const ask = byTestId<HTMLInputElement>(target, 'chat-may-ask');
    const takes = byTestId<HTMLInputElement>(target, 'chat-takes-work');
    expect(ask.checked).toBe(false);
    expect(takes.checked).toBe(false);

    backend.unattended.mockResolvedValue(state({ helpers: [{ chat: id, name: 'chat-1', may_ask: true, takes: false }] }));
    click(ask);
    await settle();
    expect(backend.setMayAsk).toHaveBeenCalledWith(id, true);
    expect(ask.checked).toBe(true);
    expect(byTestId(target, 'chat-name-note').textContent).toContain('chat-1');
    expect(target.querySelector('[data-testid="chat-takes-told"]')).toBeNull();

    backend.unattended.mockResolvedValue(state({ helpers: [{ chat: id, name: 'chat-1', may_ask: true, takes: true }], takes_told: true }));
    click(takes);
    await settle();
    expect(backend.setTakesWork).toHaveBeenCalledWith(id, true);
    expect(byTestId(target, 'chat-takes-told').textContent).toContain('another service');
  });

  it('tells two chats without a title apart by the newest request in each', async () => {
    const named = (id: string, title?: string) => chat({ chat: { chat: id, site: 'qwen', site_name: 'Qwen', ...(title === undefined ? {} : { title }) } });
    const { app } = await started(
      snapshot({
        chat_access: [named('a'), named('b'), named('c', 'Trip plan'), named('d')],
        history: [
          row({ task: 't4', goal: `List my folder ${HOSTILE.html}`, chat: { chat: 'a' } }),
          row({ task: 't3', goal: 'x'.repeat(200), chat: { chat: 'b' } }),
          row({ task: 't2', goal: 'Something older', chat: { chat: 'a' } }),
          row({ task: 't1', goal: 'Plan the trip', chat: { chat: 'c' } }),
        ],
      }),
    );
    const { target } = render(StatusScreen, { app, go: () => undefined });
    const last = allByTestId(target, 'chat-access-row').map((r) => r.querySelector('[data-testid="chat-last-request"]')?.textContent ?? null);
    expect(last[0]).toContain('List my folder');
    expect(last[0]).not.toContain('Something older');
    expect(last[1]?.length).toBeLessThan(90);
    expect(last.slice(2)).toEqual([null, null]);
    expect(injected(target)).toEqual([]);
  });

  it('stays off when the app refuses, and says the level of a chat that was asked', async () => {
    const { app, backend } = await started(snapshot({ scopes: [scope()], chat_access: [chat({ asked: 'read_only' })] }));
    backend.unattended.mockResolvedValue(state({ takes_told: true }));
    backend.setTakesWork.mockRejectedValueOnce({ code: 'refused', message: 'Not saved.' });
    const { target } = render(StatusScreen, { app, go: () => undefined });
    await settle();
    const takes = byTestId<HTMLInputElement>(target, 'chat-takes-work');
    click(takes);
    await settle();
    expect(takes.checked).toBe(false);
    expect(byTestId(target, 'chat-access-error').textContent).toContain('Not saved.');
    expect(byTestId(target, 'chat-asked-note').textContent).toContain('Another chat asked this one');
  });
});

describe('Approving a question to another chat', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('shows the whole text as text to send, and who asked', async () => {
    const question = preview({
      call_id: 'a1',
      tool: 'chat.ask',
      risk: 'external',
      reversible: false,
      effects: [],
      summary: 'Ask chat-2, a chat on ChatGPT',
      external: { server: 'Galamay', tool: 'chat.ask', arguments: `Look at this: ${HOSTILE.html}`, complete: true, read_only: false, destructive: false },
    });
    const waiting = { ...approval('t1', [question]), asked_by: `chat-1 (${HOSTILE.html})` };
    const { app } = await started(snapshot({ approvals: [waiting] }));
    app.screen = 'approvals';
    const { target } = render(ApprovalsScreen, { app });
    showAll();
    flushSync();
    vi.advanceTimersByTime(ARM_DELAY_MS + 10);
    flushSync();
    expect(byTestId(target, 'external-warning').textContent).toContain('counts it like a message of yours');
    expect(target.querySelector('[data-testid="external-server"]')).toBeNull();
    expect(byTestId(target, 'external-arguments').textContent).toContain('Look at this');
    expect(target.textContent).toContain('Sends a message to another chat');
    expect(target.textContent).not.toContain('connected server');
    expect(byTestId(target, 'approval-asked-by').textContent).toContain('chat-1');
    expect(injected(target)).toEqual([]);
  });
});
