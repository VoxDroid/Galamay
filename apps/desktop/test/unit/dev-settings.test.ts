// Settings: masking values that look like secrets, and the developers' control
// server with its token. And the check of a chat site's page, on Status and in
// an opened task.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import TaskDetail from '../../src/screens/TaskDetail.svelte';
import { CONTROL_WORDS, SAFETY_WORDS, SITE_CHECK_WORDS } from '../../src/lib/text.ts';
import type { ControlStatus, HistoryRow } from '../../src/lib/types.ts';
import { ENDPOINT, TOKEN, byTestId, chatLabel, click, fakeClipboard, probe, render, row, settle, snapshot, started } from './helpers.ts';

const fail = (message = 'Galamay could not save this. Try again.'): { code: string; message: string } => ({ code: 'failed', message });
const NOT_DONE = 'Not done.';

function text(el: Element): string {
  return el.textContent.replace(/\s+/g, ' ').trim();
}

describe('Folder notes: whether the notes go to the AI at the start of a new chat', () => {
  it('is on by default, keeps the masking choice as it is, and saves its own choice', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const box = byTestId<HTMLInputElement>(target, 'notes-in-new-chats');
    expect(box.checked).toBe(true);
    expect(byTestId(target, 'notes-settings').querySelector('legend')?.textContent).toBe('Folder notes');
    expect(text(byTestId(target, 'notes-in-new-chats-help'))).toContain('marked as your notes');
    click(box);
    await settle();
    expect(backend.setSafetySettings).toHaveBeenLastCalledWith({ mask_secrets: true, notes_in_new_chats: false, pause_on_model_change: false });
    expect(app.safetySettings).toEqual({ mask_secrets: true, notes_in_new_chats: false, pause_on_model_change: false });
    expect(box.checked).toBe(false);
    // Turning it on asks nothing, and masking stays as it was.
    click(box);
    await settle();
    expect(backend.setSafetySettings).toHaveBeenLastCalledWith({ mask_secrets: true, notes_in_new_chats: true, pause_on_model_change: false });
    expect(box.checked).toBe(true);
  });

  it('keeps the box as it was and shows the error line when saving fails', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const box = byTestId<HTMLInputElement>(target, 'notes-in-new-chats');
    backend.setSafetySettings.mockRejectedValueOnce(fail('The safety settings could not be saved.'));
    click(box);
    await settle();
    expect(box.checked).toBe(true);
    expect(app.safetySettings?.notes_in_new_chats).toBe(true);
    expect(byTestId(target, 'notes-error').textContent).toContain('The safety settings could not be saved.');
  });
});

describe('Safety: masking values that look like secrets', () => {
  it('is on by default, says what it does in the quiet style, and asks before it is turned off', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    const box = byTestId<HTMLInputElement>(target, 'mask-secrets');
    expect(box.checked).toBe(true);
    expect(box.closest('label')?.textContent).toContain('Mask values that look like secrets');
    expect(text(byTestId(target, 'mask-secrets-help'))).toBe(
      'Before a result is typed into a chat, values that look like passwords, keys or tokens become [masked by Galamay]. Your files are not changed. It can miss an unusual one.',
    );
    expect(byTestId(target, 'safety-settings').querySelector('legend')?.textContent).toBe('Safety');

    click(box);
    await settle();
    expect(backend.setSafetySettings).not.toHaveBeenCalled();
    expect(box.checked).toBe(true);
    const q = byTestId(target, 'mask-off-confirm');
    expect(q.querySelector('p')?.textContent).toBe('Turn masking off?');
    expect(text(q)).toContain('Chats can then receive passwords, keys and tokens from your files and command output.');
    expect(text(q)).toContain('Cancel');
    expect(box.disabled || box.closest('fieldset')?.disabled).toBe(true);
    expect(document.activeElement?.textContent).toBe('Cancel');

    click(byTestId(target, 'mask-off-confirm-yes'));
    await settle();
    expect(backend.setSafetySettings).toHaveBeenCalledTimes(1);
    expect(backend.setSafetySettings).toHaveBeenLastCalledWith({ mask_secrets: false, notes_in_new_chats: true, pause_on_model_change: false });
    expect(target.querySelector('[data-testid="mask-off-confirm"]')).toBeNull();
    expect(box.checked).toBe(false);
    expect(app.safetySettings?.mask_secrets).toBe(false);

    // Turning it on again asks nothing.
    click(box);
    await settle();
    expect(target.querySelector('[data-testid="mask-off-confirm"]')).toBeNull();
    expect(backend.setSafetySettings).toHaveBeenLastCalledWith({ mask_secrets: true, notes_in_new_chats: true, pause_on_model_change: false });
    expect(box.checked).toBe(true);
  });

  it('changes nothing when the question is cancelled, and gives the focus back to the box', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    const box = byTestId<HTMLInputElement>(target, 'mask-secrets');
    click(box);
    await settle();
    const cancel = [...byTestId(target, 'mask-off-confirm').querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel');
    click(cancel as Element);
    await settle();
    expect(target.querySelector('[data-testid="mask-off-confirm"]')).toBeNull();
    expect(backend.setSafetySettings).not.toHaveBeenCalled();
    expect(box.checked).toBe(true);
    expect(document.activeElement).toBe(box);
  });

  it('shows the existing error line and keeps the switch as it was when saving fails', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    const box = byTestId<HTMLInputElement>(target, 'mask-secrets');
    backend.setSafetySettings.mockRejectedValueOnce(fail('The safety settings could not be saved.'));
    click(box);
    await settle();
    click(byTestId(target, 'mask-off-confirm-yes'));
    await settle();
    expect(byTestId(target, 'safety-error').textContent).toContain(NOT_DONE);
    expect(byTestId(target, 'safety-error').textContent).toContain('The safety settings could not be saved.');
    expect(box.checked).toBe(true);
    expect(app.safetySettings?.mask_secrets).toBe(true);

    // Asked again, it goes through; then turning it on again fails.
    click(box);
    await settle();
    expect(target.querySelector('[data-testid="safety-error"]')).toBeNull();
    click(byTestId(target, 'mask-off-confirm-yes'));
    await settle();
    expect(box.checked).toBe(false);
    backend.setSafetySettings.mockRejectedValueOnce(fail('The safety settings could not be saved.'));
    click(box);
    await settle();
    expect(box.checked).toBe(false);
    expect(byTestId(target, 'safety-error').textContent).toContain(NOT_DONE);
  });

  it('is not offered while the engine is not running', async () => {
    const { app } = await started(snapshot({ safety_settings: null }));
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    expect(byTestId<HTMLInputElement>(target, 'mask-secrets').closest('fieldset')?.disabled).toBe(true);
  });
});

describe('For developers: the control server', () => {
  const on: ControlStatus = { enabled: true, allow_send: false, allow_mode_switch: true, endpoint: ENDPOINT };

  it('is the last group of Advanced, off by default, with no address, and sending cannot be switched on', async () => {
    const { app } = await started();
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const group = byTestId(target, 'control-settings');
    expect([...target.querySelectorAll('details.fold')].at(-1)?.contains(group)).toBe(true);
    expect(group.querySelector('legend')?.textContent).toBe('Control server');
    const server = byTestId<HTMLInputElement>(target, 'control-server');
    const send = byTestId<HTMLInputElement>(target, 'control-send');
    expect(server.checked).toBe(false);
    expect(server.closest('label')?.textContent).toContain('Control server');
    expect(text(byTestId(target, 'control-server-help'))).toBe(
      "A program on this computer, such as a coding agent, can see Galamay's chats, tasks and events. It cannot approve a request, grant a folder or change a setting.",
    );
    expect(send.checked).toBe(false);
    expect(send.disabled).toBe(true);
    expect(send.closest('label')?.textContent).toContain('Allow sending messages into chats');
    expect(text(byTestId(target, 'control-send-help'))).toBe(
      'It can then write in a chat as you: once every 10 seconds per chat, 30 an hour in all. Only for a program you trust.',
    );
    expect(target.querySelector('[data-testid="control-endpoint"]')).toBeNull();
    expect(target.textContent).not.toContain(TOKEN);
  });

  it('asks before it turns on, then shows the address and keeps the token hidden until Show', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const server = byTestId<HTMLInputElement>(target, 'control-server');
    click(server);
    await settle();
    expect(backend.setControlSettings).not.toHaveBeenCalled();
    expect(server.checked).toBe(false);
    const q = byTestId(target, 'control-on-confirm');
    expect(q.querySelector('p')?.textContent).toBe('Turn the control server on?');
    expect(text(q)).toContain(
      'Any program running under your user account can then read chat titles, task summaries, results and events.',
    );
    expect(document.activeElement?.textContent).toBe('Cancel');

    click(byTestId(target, 'control-on-confirm-yes'));
    await settle();
    expect(backend.setControlSettings).toHaveBeenCalledWith({ enabled: true, allow_send: false, allow_mode_switch: true });
    expect(target.querySelector('[data-testid="control-on-confirm"]')).toBeNull();
    expect(server.checked).toBe(true);
    expect(byTestId(target, 'control-address').textContent).toBe(ENDPOINT.url);
    expect(byTestId(target, 'control-token-note').textContent).toBe('The token changes every time the control server starts.');

    // The token is dots: nothing the screen shows holds it, in text or in any attribute.
    const token = byTestId(target, 'control-token');
    expect(token.textContent).toMatch(/^•+$/u);
    expect(target.textContent).not.toContain(TOKEN);
    expect([...target.querySelectorAll('*')].some((el) => [...el.attributes].some((a) => a.value.includes(TOKEN)))).toBe(false);
    const toggle = byTestId(target, 'control-token-toggle');
    expect(toggle.textContent).toBe('Show');
    expect(toggle.getAttribute('aria-pressed')).toBe('false');
    click(toggle);
    await settle();
    expect(byTestId(target, 'control-token').textContent).toBe(TOKEN);
    expect(byTestId(target, 'control-token-toggle').textContent).toBe('Hide');
    click(byTestId(target, 'control-token-toggle'));
    await settle();
    expect(target.textContent).not.toContain(TOKEN);
  });

  it('copies the address and the token with the copy button, the token without showing it', async () => {
    const written = fakeClipboard();
    const { app } = await started(snapshot({ control: on }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    click(byTestId(target, 'control-address-copy'));
    await settle();
    click(byTestId(target, 'control-token-copy'));
    await settle();
    expect(written).toEqual([ENDPOINT.url, TOKEN]);
    expect(byTestId(target, 'control-token-copy-said').textContent).toBe('Copied');
    expect(target.textContent).not.toContain(TOKEN);
  });

  it('changes nothing when the question is cancelled', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const server = byTestId<HTMLInputElement>(target, 'control-server');
    click(server);
    await settle();
    const cancel = [...byTestId(target, 'control-on-confirm').querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel');
    click(cancel as Element);
    await settle();
    expect(target.querySelector('[data-testid="control-on-confirm"]')).toBeNull();
    expect(backend.setControlSettings).not.toHaveBeenCalled();
    expect(server.checked).toBe(false);
    expect(document.activeElement).toBe(server);
  });

  it('asks before sending is allowed, which needs the server on, and turns sending off at once', async () => {
    const { app, backend } = await started(snapshot({ control: on }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const send = byTestId<HTMLInputElement>(target, 'control-send');
    expect(send.disabled).toBe(false);
    click(send);
    await settle();
    expect(backend.setControlSettings).not.toHaveBeenCalled();
    expect(send.checked).toBe(false);
    const q = byTestId(target, 'control-send-confirm');
    expect(q.querySelector('p')?.textContent).toBe('Allow sending?');
    expect(text(q)).toContain('A program on this computer can then write messages in your signed-in chats. It still cannot approve anything.');
    expect(document.activeElement?.textContent).toBe('Cancel');
    const cancel = [...q.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel');
    click(cancel as Element);
    await settle();
    expect(backend.setControlSettings).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(send);

    click(send);
    await settle();
    click(byTestId(target, 'control-send-confirm-yes'));
    await settle();
    expect(backend.setControlSettings).toHaveBeenLastCalledWith({ enabled: true, allow_send: true, allow_mode_switch: true });
    expect(send.checked).toBe(true);
    expect(app.control?.allow_send).toBe(true);

    click(send);
    await settle();
    expect(target.querySelector('[data-testid="control-send-confirm"]')).toBeNull();
    expect(backend.setControlSettings).toHaveBeenLastCalledWith({ enabled: true, allow_send: false, allow_mode_switch: true });
    expect(send.checked).toBe(false);
  });

  it('turns off at once, turns sending off with it and says so, and drops the address', async () => {
    const { app, backend } = await started(snapshot({ control: { ...on, allow_send: true } }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const server = byTestId<HTMLInputElement>(target, 'control-server');
    click(byTestId(target, 'control-token-toggle'));
    await settle();
    expect(byTestId(target, 'control-token').textContent).toBe(TOKEN);
    click(server);
    await settle();
    expect(target.querySelector('[data-testid="control-on-confirm"]')).toBeNull();
    expect(backend.setControlSettings).toHaveBeenLastCalledWith({ enabled: false, allow_send: false, allow_mode_switch: true });
    expect(server.checked).toBe(false);
    expect(byTestId<HTMLInputElement>(target, 'control-send').checked).toBe(false);
    expect(byTestId<HTMLInputElement>(target, 'control-send').disabled).toBe(true);
    expect(target.querySelector('[data-testid="control-endpoint"]')).toBeNull();
    expect(target.textContent).not.toContain(TOKEN);
    expect(byTestId(target, 'control-note').querySelector('p')?.textContent.trim()).toBe(
      'The control server is off. Sending messages into chats is off too.',
    );
  });

  it('says only that it is off when sending was off already, and hides a token that was shown', async () => {
    const { app } = await started(snapshot({ control: on }));
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    click(byTestId(target, 'control-server'));
    await settle();
    expect(byTestId(target, 'control-note').querySelector('p')?.textContent.trim()).toBe('The control server is off.');
    // Turned on again, the token is hidden again, whatever it was before.
    click(byTestId(target, 'control-server'));
    await settle();
    click(byTestId(target, 'control-on-confirm-yes'));
    await settle();
    expect(target.textContent).not.toContain(TOKEN);
  });

  it('shows the existing error line and puts each switch back when saving fails', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    const server = byTestId<HTMLInputElement>(target, 'control-server');
    backend.setControlSettings.mockRejectedValueOnce(fail('The control server could not start.'));
    click(server);
    await settle();
    click(byTestId(target, 'control-on-confirm-yes'));
    await settle();
    expect(byTestId(target, 'control-error').textContent).toContain(NOT_DONE);
    expect(byTestId(target, 'control-error').textContent).toContain('The control server could not start.');
    expect(server.checked).toBe(false);
    expect(app.control?.enabled).toBe(false);
    expect(target.querySelector('[data-testid="control-endpoint"]')).toBeNull();

    click(server);
    await settle();
    click(byTestId(target, 'control-on-confirm-yes'));
    await settle();
    expect(server.checked).toBe(true);
    expect(target.querySelector('[data-testid="control-error"]')).toBeNull();

    // Sending, on and off.
    const send = byTestId<HTMLInputElement>(target, 'control-send');
    backend.setControlSettings.mockRejectedValueOnce(fail('The control settings could not be saved.'));
    click(send);
    await settle();
    click(byTestId(target, 'control-send-confirm-yes'));
    await settle();
    expect(send.checked).toBe(false);
    expect(byTestId(target, 'control-error').textContent).toContain(NOT_DONE);
    click(send);
    await settle();
    click(byTestId(target, 'control-send-confirm-yes'));
    await settle();
    expect(send.checked).toBe(true);
    backend.setControlSettings.mockRejectedValueOnce(fail('The control settings could not be saved.'));
    click(send);
    await settle();
    expect(send.checked).toBe(true);
    expect(byTestId(target, 'control-error').textContent).toContain(NOT_DONE);

    // Turning the server off.
    backend.setControlSettings.mockRejectedValueOnce(fail('The control server could not stop.'));
    click(server);
    await settle();
    expect(server.checked).toBe(true);
    expect(byTestId(target, 'control-error').textContent).toContain('The control server could not stop.');
    expect(target.querySelector('[data-testid="control-note"]')).toBeNull();
  });

  it('reads the status again on resync: a new address and token, or the server gone', async () => {
    const snap = snapshot({ control: on });
    const { app, backend } = await started(snap);
    const { target } = render(SettingsScreen, { app, part: 'developers' });
    expect(byTestId(target, 'control-address').textContent).toBe('http://127.0.0.1:50321/mcp');
    backend.snapshot.mockResolvedValue({ ...snap, control: { ...on, endpoint: { url: 'http://127.0.0.1:50999/mcp', token: 'tk-new' } } });
    backend.emit({ kind: 'resync' });
    await settle();
    expect(byTestId(target, 'control-address').textContent).toBe('http://127.0.0.1:50999/mcp');
    expect(target.textContent).not.toContain('tk-new');
    backend.snapshot.mockResolvedValue({ ...snap, control: { enabled: false, allow_send: false, allow_mode_switch: true, endpoint: null } });
    backend.emit({ kind: 'resync' });
    await settle();
    expect(target.querySelector('[data-testid="control-endpoint"]')).toBeNull();
    expect(byTestId<HTMLInputElement>(target, 'control-server').checked).toBe(false);
  });

  it('has the words of the brief', () => {
    expect(SAFETY_WORDS.offConfirm).toBe('Turn masking off');
    expect(CONTROL_WORDS.onConfirm).toBe('Turn on the control server');
    expect(CONTROL_WORDS.sendConfirm).toBe('Allow sending');
  });
});

describe('The check of a chat site', () => {
  const T1 = 't00000000000000a1';
  const live = (over: Partial<HistoryRow> = {}): HistoryRow =>
    row({ task: T1, goal: 'Sort my downloads', state: 'running', live: true, chat: chatLabel(), tab: 1, ...over });
  const failing = probe({ ok: false, at_ms: 1_765_180_800_000 });
  const WARNING = "This site's page does not look the way Galamay expects. Sending or reading may fail until Galamay is updated.";

  beforeEach(() => {
    vi.useFakeTimers({ now: 1_765_180_900_000 });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('says nothing on Status when there is no report or the report is fine', async () => {
    const { app, backend } = await started(snapshot({ history: [live()], probes: [probe()] }));
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    expect(target.querySelector('[data-testid="site-check"]')).toBeNull();
    expect(target.textContent).not.toContain('does not look the way Galamay expects');
    expect(backend.probeChat).not.toHaveBeenCalled();
    const none = await started(snapshot({ history: [live()] }));
    const second = render(StatusScreen, { app: none.app, go: vi.fn() });
    expect(second.target.querySelector('[data-testid="site-check"]')).toBeNull();
  });

  it("puts one quiet warning under the chat's name when the last report is not fine, with Check again", async () => {
    const { app } = await started(snapshot({ history: [live()], probes: [failing] }));
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    const chat = byTestId(target, 'live-chat');
    expect(text(byTestId(chat, 'site-check-warning'))).toBe(WARNING);
    expect(byTestId(chat, 'site-check-run').textContent).toBe('Check again');
    const order = [...chat.children].map((c) => c.tagName + (c.getAttribute('data-testid') ?? ''));
    expect(order.slice(0, 2)).toEqual(['P', 'DIVsite-check']);
    expect(chat.children[0]?.querySelector('[data-testid="chat-name"]')).not.toBeNull();
  });

  it('asks again with the tab, and says when the page looks as expected now', async () => {
    const { app, backend } = await started(snapshot({ history: [live()], probes: [failing] }));
    backend.probeChat.mockResolvedValue(probe({ ok: true, at_ms: 1_765_180_899_000 }));
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    click(byTestId(target, 'site-check-run'));
    await settle();
    expect(backend.probeChat).toHaveBeenCalledWith(1);
    expect(text(byTestId(target, 'site-check-answer'))).toBe('Checked just now: the page looks as expected.');
    expect(target.querySelector('[data-testid="site-check-warning"]')).toBeNull();
    expect(target.querySelector('[data-testid="site-check-run"]')).toBeNull();
    expect(app.probes[1]?.ok).toBe(true);
    // The line goes away by itself.
    vi.advanceTimersByTime(31_000);
    await settle();
    expect(target.querySelector('[data-testid="site-check"]')).toBeNull();
  });

  it('shows the warning again when the page still does not look as expected', async () => {
    const { app, backend } = await started(snapshot({ history: [live()], probes: [failing] }));
    backend.probeChat.mockResolvedValue(probe({ ok: false, at_ms: 1_765_180_899_000 }));
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    click(byTestId(target, 'site-check-run'));
    await settle();
    expect(text(byTestId(target, 'site-check-warning'))).toBe(WARNING);
    expect(target.querySelector('[data-testid="site-check-answer"]')).toBeNull();
    expect(app.probes[1]?.at_ms).toBe(1_765_180_899_000);
  });

  it('says so when the browser gave no answer, and shows the existing error line when the check fails', async () => {
    const { app, backend } = await started(snapshot({ history: [live()], probes: [failing] }));
    backend.probeChat.mockResolvedValueOnce(null);
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    click(byTestId(target, 'site-check-run'));
    await settle();
    expect(text(byTestId(target, 'site-check-answer'))).toBe("The browser did not answer. Is the chat's tab still open?");
    expect(byTestId(target, 'site-check-warning')).toBeTruthy();
    expect(app.probes[1]?.ok).toBe(false);

    backend.probeChat.mockRejectedValueOnce({ code: 'engine_down', message: "Galamay's engine is not running, so this cannot be done right now." });
    click(byTestId(target, 'site-check-run'));
    await settle();
    expect(target.querySelector('[data-testid="site-check-answer"]')).toBeNull();
    expect(byTestId(target, 'site-check-error').textContent).toContain(NOT_DONE);
    expect(byTestId(target, 'site-check-error').textContent).toContain("Galamay's engine is not running");
  });

  it('shows that it is checking, and does not ask twice at once', async () => {
    const { app, backend } = await started(snapshot({ history: [live()], probes: [failing] }));
    let send: (r: ReturnType<typeof probe>) => void = () => undefined;
    backend.probeChat.mockReturnValueOnce(new Promise((r) => (send = r)));
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    click(byTestId(target, 'site-check-run'));
    await settle();
    expect(byTestId(target, 'site-check-checking').textContent).toBe('Checking the page.');
    expect(byTestId<HTMLButtonElement>(target, 'site-check-run').disabled).toBe(true);
    click(byTestId(target, 'site-check-run'));
    expect(backend.probeChat).toHaveBeenCalledTimes(1);
    send(probe({ ok: true, at_ms: 1_765_180_899_000 }));
    await settle();
    expect(target.querySelector('[data-testid="site-check-checking"]')).toBeNull();
  });

  it("takes a report from the engine's event without asking for anything again", async () => {
    const { app, backend } = await started(snapshot({ history: [live()] }));
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    backend.snapshot.mockClear();
    backend.status.mockClear();
    backend.history.mockClear();
    backend.emit({ kind: 'engine', event: { event: 'probe_report', report: failing } });
    await vi.advanceTimersByTimeAsync(200);
    await settle();
    expect(text(byTestId(target, 'site-check-warning'))).toBe(WARNING);
    expect(backend.snapshot).not.toHaveBeenCalled();
    expect(backend.status).not.toHaveBeenCalled();
    expect(backend.history).not.toHaveBeenCalled();
    expect(backend.probeChat).not.toHaveBeenCalled();

    // A newer report that is fine clears it; an older one that came late does not bring it back.
    backend.emit({ kind: 'engine', event: { event: 'probe_report', report: probe({ ok: true, at_ms: failing.at_ms + 5000 }) } });
    await settle();
    expect(target.querySelector('[data-testid="site-check"]')).toBeNull();
    backend.emit({ kind: 'engine', event: { event: 'probe_report', report: failing } });
    await settle();
    expect(target.querySelector('[data-testid="site-check"]')).toBeNull();
  });

  it('keeps the report of each chat apart', async () => {
    const { app } = await started(
      snapshot({
        history: [live(), live({ task: 't00000000000000b2', tab: 2, chat: chatLabel({ chat: 'chat2', title: 'Second chat' }) })],
        probes: [probe({ tab: 2, ok: false })],
      }),
    );
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    const chats = [...target.querySelectorAll('[data-testid="live-chat"]')];
    expect(chats).toHaveLength(2);
    expect(chats[0]?.querySelector('[data-testid="site-check"]')).toBeNull();
    expect(chats[1]?.querySelector('[data-testid="site-check-warning"]')).not.toBeNull();
  });

  it('is always offered in the opened task, as a text button, and asks about that chat', async () => {
    const { app, backend } = await started(snapshot({ history: [live()] }));
    const { target } = render(TaskDetail, { app, row: app.history[0] as HistoryRow });
    const run = byTestId(target, 'site-check-run');
    expect(run.textContent).toBe("Check this site's page");
    expect(run.classList.contains('text-btn')).toBe(true);
    expect(target.querySelector('[data-testid="site-check-warning"]')).toBeNull();
    click(run);
    await settle();
    expect(backend.probeChat).toHaveBeenCalledWith(1);
    expect(text(byTestId(target, 'site-check-answer'))).toBe('Checked just now: the page looks as expected.');
    expect(byTestId(target, 'site-check-run').textContent).toBe("Check this site's page");
  });

  it('says in the opened task, too, that the page does not look as expected', async () => {
    const { app } = await started(snapshot({ history: [live()], probes: [failing] }));
    const { target } = render(TaskDetail, { app, row: app.history[0] as HistoryRow });
    expect(text(byTestId(target, 'site-check-warning'))).toBe(WARNING);
    expect(byTestId(target, 'site-check-run').textContent).toBe('Check again');
  });

  it('is not offered for a task whose chat tab is not known', async () => {
    const { app } = await started(snapshot({ history: [live({ tab: null })] }));
    const { target } = render(TaskDetail, { app, row: app.history[0] as HistoryRow });
    expect(target.querySelector('[data-testid="site-check"]')).toBeNull();
  });

  it('has the words of the brief', () => {
    expect(SITE_CHECK_WORDS.warning).toBe(WARNING);
  });
});

describe('The chosen model', () => {
  it('pausing on a change is off by default, and the box saves the choice', async () => {
    const { app, backend } = await started();
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    const box = byTestId<HTMLInputElement>(target, 'pause-on-model-change');
    expect(box.checked).toBe(false);
    expect(box.closest('label')?.textContent).toContain('Pause the task when the model changes');
    click(box);
    await settle();
    expect(backend.setSafetySettings).toHaveBeenLastCalledWith({ mask_secrets: true, notes_in_new_chats: true, pause_on_model_change: true });
    expect(box.checked).toBe(true);
  });

  it('is shown with the chat of a task on Status and in the task', async () => {
    const chat = chatLabel({ model: 'Fast' });
    const task = row({ live: true, state: 'running', tab: 4, chat });
    const { app } = await started(snapshot({ history: [task] }));
    const status = render(StatusScreen, { app, go: () => undefined }).target;
    expect(byTestId(status, 'chat-model').textContent).toBe('Fast');
    const detail = render(TaskDetail, { app, row: task }).target;
    expect(text(byTestId(detail, 'task-model'))).toBe(', model Fast');
  });
});
