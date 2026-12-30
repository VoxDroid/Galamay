// Settings when something does not go to plan: a save the engine refuses, an
// engine that is not running, or one that stops between a press and its answer.
import { flushSync } from 'svelte';
import { describe, expect, it, vi, type Mock } from 'vitest';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import type { AppState, Screen } from '../../src/lib/state.svelte.ts';
import type { ControlStatus, Snapshot, WebSettings } from '../../src/lib/types.ts';
import { ENDPOINT, approval, buttonByText, byTestId, click, preview, processSettings, render, settle, snapshot, started, type FakeBackend } from './helpers.ts';

const WORDS = 'The setting could not be saved.';
const refused = { code: 'failed', message: WORDS };
const web: WebSettings = { enabled: true, allow_local: false, read_hosts: ['docs.rs'], write_hosts: ['api.example.com'], search_source: 'duckduckgo', searxng_url: '' };
const on: ControlStatus = { enabled: true, allow_send: false, allow_mode_switch: true, endpoint: ENDPOINT };

async function screen(over: Partial<Snapshot> = {}, w: WebSettings = web, part: Screen = 'privacy') {
  const s = await started(snapshot(over));
  s.backend.webSettings.mockResolvedValue(w);
  await s.app.loadWebSettings();
  const shown = render(SettingsScreen, { app: s.app, go: vi.fn(), part });
  await settle();
  return { ...s, ...shown };
}

const box = (t: ParentNode, id: string): HTMLInputElement => byTestId<HTMLInputElement>(t, id);
const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(t: ParentNode, id: string): Promise<void> {
  await settle();
  click(byTestId(t, id));
  await settle();
}

function type(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

/** Shows the failure by its words, then closes it. */
function closeFailure(t: ParentNode, id: string): void {
  expect(byTestId(t, id).textContent).toContain(WORDS);
  click(buttonByText(byTestId(t, id), 'Dismiss'));
  expect(absent(t, id)).toBe(true);
}

describe('A save the engine refuses', () => {
  const cases: [string, (b: FakeBackend) => void, string, string, boolean, Screen][] = [
    ['closing the window', (b) => b.setCloseWindow.mockRejectedValueOnce(refused), 'close-window-tray', 'settings-error', false, 'general'],
    ['starting at sign-in', (b) => b.setStartAtLogin.mockRejectedValueOnce(refused), 'start-at-login', 'start-error', false, 'general'],
    ['the notification', (b) => b.setNotifyWhenHidden.mockRejectedValueOnce(refused), 'notify-when-hidden', 'notify-error', true, 'general'],
    ['long results as files', (b) => b.setAttachmentSettings.mockRejectedValueOnce(refused), 'long-results-as-file', 'attach-error', false, 'developers'],
    ['files the AI attaches', (b) => b.setAttachmentSettings.mockRejectedValueOnce(refused), 'ai-attachments', 'attach-error', true, 'developers'],
    ['pausing on a model change', (b) => b.setSafetySettings.mockRejectedValueOnce(refused), 'pause-on-model-change', 'safety-error', false, 'privacy'],
    ['the web tools', (b) => b.setWebSettings.mockRejectedValueOnce(refused), 'web-enabled', 'web-error', true, 'privacy'],
    ['the process settings', (b) => b.setProcessSettings.mockRejectedValueOnce(refused), 'on-quit-leave', 'commands-settings-error', false, 'developers'],
  ];

  it.each(cases)('is said, and the choice goes back: %s', async (_name, fail, control, error, was, part) => {
    const { backend, target } = await screen({}, web, part);
    fail(backend);
    await press(target, control);
    // A radio of the process settings is redrawn from what the engine holds.
    if (control !== 'on-quit-leave') expect(box(target, control).checked).toBe(was);
    expect(absent(target, 'commands-settings-note')).toBe(true);
    closeFailure(target, error);
  });

  it('is said for the mode too, and the mode in force stays chosen', async () => {
    const { backend, target } = await screen();
    backend.setMode.mockRejectedValueOnce(refused);
    await press(target, 'mode-accept_edits');
    expect(box(target, 'mode-manual').checked).toBe(true);
    expect(box(target, 'mode-accept_edits').checked).toBe(false);
    closeFailure(target, 'mode-error');
  });

  it('keeps the question about local addresses from turning them on', async () => {
    const { backend, app, target } = await screen();
    await press(target, 'web-allow-local');
    backend.setWebSettings.mockRejectedValueOnce(refused);
    await press(target, 'web-local-confirm-yes');
    expect(box(target, 'web-allow-local').checked).toBe(false);
    expect(app.webSettings?.allow_local).toBe(false);
    closeFailure(target, 'web-error');
  });

  it('keeps local addresses allowed, and says so, when forbidding them was not saved', async () => {
    const { backend, target } = await screen({}, { ...web, allow_local: true });
    backend.setWebSettings.mockRejectedValueOnce(refused);
    await press(target, 'web-allow-local');
    expect(box(target, 'web-allow-local').checked).toBe(true);
    closeFailure(target, 'web-error');
  });

  it('keeps searching where it did when going back to DuckDuckGo was not saved', async () => {
    const { backend, target } = await screen({}, { ...web, search_source: 'searxng', searxng_url: 'https://search.example.org' });
    backend.setWebSettings.mockRejectedValueOnce(refused);
    await press(target, 'web-search-duckduckgo');
    expect(box(target, 'web-search-searxng').checked).toBe(true);
    expect(box(target, 'web-search-duckduckgo').checked).toBe(false);
    closeFailure(target, 'web-error');
  });
});

describe('With the engine not running', () => {
  async function off(part: Screen) {
    const { app } = await started(snapshot({ safety_settings: null, attachment_settings: null, process_settings: null, control: null }));
    app.status = null;
    app.webSettings = null;
    const { target } = render(SettingsScreen, { app, part });
    await settle();
    return target;
  }

  it('offers no change of the mode or of the web, and shows the safe defaults', async () => {
    const target = await off('privacy');
    expect(byTestId<HTMLFieldSetElement>(target, 'mode-choices').disabled).toBe(true);
    expect(byTestId(target, 'mode-choices').textContent).toContain("can be changed while Galamay's engine runs");
    expect([box(target, 'mask-secrets').checked, box(target, 'pause-on-model-change').checked]).toEqual([true, false]);
    expect(byTestId<HTMLFieldSetElement>(target, 'web-settings').disabled).toBe(true);
    expect([box(target, 'web-enabled').checked, box(target, 'web-allow-local').checked, box(target, 'web-search-duckduckgo').checked]).toEqual([true, false, true]);
    expect([byTestId<HTMLTextAreaElement>(target, 'web-read-hosts').value, byTestId<HTMLTextAreaElement>(target, 'web-write-hosts').value]).toEqual(['', '']);
  });

  it('offers no change of programs, attachments or the control server', async () => {
    const target = await off('developers');
    const commands = byTestId<HTMLFieldSetElement>(target, 'commands-settings');
    expect(commands.disabled).toBe(true);
    expect(commands.textContent).toContain("can be changed while Galamay's engine runs");
    expect([box(target, 'on-quit-stop').checked, box(target, 'local-time-on').checked, box(target, 'logs-seven-days').checked]).toEqual([true, true, true]);
    expect(absent(target, 'clear-logs')).toBe(true);
    expect([box(target, 'long-results-as-file').checked, box(target, 'ai-attachments').checked]).toEqual([false, true]);
    expect(box(target, 'notes-in-new-chats').checked).toBe(true);
    expect(box(target, 'control-server').disabled).toBe(true);
    expect([box(target, 'control-server').checked, box(target, 'control-send').checked, box(target, 'control-mode-switch').checked]).toEqual([false, false, true]);
  });

  it('sets no mode when the engine stopped as the choice was made', async () => {
    const { app, backend, target } = await screen();
    const radio = box(target, 'mode-accept_edits');
    app.status = null;
    // The press lands before the screen is drawn again.
    radio.click();
    await settle();
    expect(backend.setMode).not.toHaveBeenCalled();
  });

  it('raises nothing when the engine stopped while the question was open and it is cancelled', async () => {
    const { app, backend, target } = await screen({ approvals: [approval('t1', [preview()])] });
    backend.modeWouldRun.mockResolvedValue(1);
    await press(target, 'mode-auto');
    app.status = null;
    await press(target, 'mode-confirm-cancel');
    expect(absent(target, 'mode-confirm')).toBe(true);
    expect(backend.setMode).not.toHaveBeenCalled();
    expect(box(target, 'mode-auto').checked).toBe(false);
  });

  it('saves no host list once the settings are gone', async () => {
    const { app, backend, target } = await screen();
    type(byTestId<HTMLTextAreaElement>(target, 'web-read-hosts'), 'other.example');
    const save = byTestId<HTMLButtonElement>(target, 'web-hosts-save');
    app.webSettings = null;
    save.click();
    await settle();
    expect(backend.setWebSettings).not.toHaveBeenCalled();
  });

  // The engine stops between the press and its answer: the settings are gone.
  const gone: [string, keyof FakeBackend, (app: AppState) => void, string, boolean, Partial<Snapshot>][] = [
    ['masking', 'setSafetySettings', (a) => (a.safetySettings = null), 'mask-secrets', true, { safety_settings: { mask_secrets: false, notes_in_new_chats: true, pause_on_model_change: false } }],
    ['pausing', 'setSafetySettings', (a) => (a.safetySettings = null), 'pause-on-model-change', false, {}],
    ['folder notes', 'setSafetySettings', (a) => (a.safetySettings = null), 'notes-in-new-chats', true, {}],
    ['long results', 'setAttachmentSettings', (a) => (a.attachmentSettings = null), 'long-results-as-file', false, {}],
    ['attached files', 'setAttachmentSettings', (a) => (a.attachmentSettings = null), 'ai-attachments', true, {}],
    ['web tools', 'setWebSettings', (a) => (a.webSettings = null), 'web-enabled', true, {}],
    ['the control server', 'setControlSettings', (a) => (a.control = null), 'control-server', false, { control: on }],
    ['sending', 'setControlSettings', (a) => (a.control = null), 'control-send', false, { control: { ...on, allow_send: true } }],
    ['changing the mode from a program', 'setControlSettings', (a) => (a.control = null), 'control-mode-switch', true, { control: on }],
  ];

  it.each(gone)('shows the safe default and why, not the press, for %s', async (name, method, drop, id, shown, over) => {
    const onPermissions = ['masking', 'pausing', 'web tools'].includes(name);
    const { app, backend, target } = await screen(over, web, onPermissions ? 'privacy' : 'developers');
    let fail: (e: unknown) => void = () => {};
    (backend[method] as ReturnType<typeof vi.fn>).mockReturnValueOnce(new Promise((_, reject) => (fail = reject)));
    await press(target, id);
    drop(app);
    fail(refused);
    await settle();
    expect(box(target, id).checked).toBe(shown);
    expect(target.textContent).toContain(WORDS);
  });

  it('keeps local addresses shown as not allowed when the settings are gone', async () => {
    const { app, backend, target } = await screen({}, { ...web, allow_local: true });
    let fail: (e: unknown) => void = () => {};
    backend.setWebSettings.mockReturnValueOnce(new Promise((_, reject) => (fail = reject)));
    await press(target, 'web-allow-local');
    app.webSettings = null;
    fail(refused);
    await settle();
    expect(box(target, 'web-allow-local').checked).toBe(false);
  });
});

describe('Command processes', () => {
  it('sends each choice back to the first one', async () => {
    const { backend, target } = await screen({ process_settings: processSettings({ on_quit: 'leave_running', local_time: 'off', log_retention: 'forever' }) }, web, 'developers');
    await press(target, 'on-quit-stop');
    expect(backend.setProcessSettings).toHaveBeenLastCalledWith(processSettings({ local_time: 'off', log_retention: 'forever' }));
    await press(target, 'local-time-on');
    expect(backend.setProcessSettings).toHaveBeenLastCalledWith(processSettings({ log_retention: 'forever' }));
    await press(target, 'logs-seven-days');
    expect(backend.setProcessSettings).toHaveBeenLastCalledWith(processSettings());
  });

  it('keeps the logs when the question is cancelled, and says when they could not be deleted', async () => {
    const { backend, target } = await screen({}, web, 'developers');
    await press(target, 'clear-logs');
    click(buttonByText(byTestId(target, 'clear-logs-confirm'), 'Cancel'));
    await settle();
    expect(backend.clearProcessLogs).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(byTestId(target, 'clear-logs'));
    await press(target, 'clear-logs');
    backend.clearProcessLogs.mockRejectedValueOnce(refused);
    await press(target, 'clear-logs-confirm-yes');
    expect(absent(target, 'commands-settings-note')).toBe(true);
    closeFailure(target, 'commands-settings-error');
  });

  it('claims no new wait when it was not saved, and closes the note of one that was', async () => {
    const { backend, target } = await screen({}, web, 'developers');
    const wait = byTestId<HTMLInputElement>(target, 'max-wait');
    type(wait, '900');
    backend.setProcessSettings.mockRejectedValueOnce(refused);
    wait.form?.requestSubmit();
    await settle();
    expect(absent(target, 'commands-settings-note')).toBe(true);
    closeFailure(target, 'commands-settings-error');
    wait.form?.requestSubmit();
    await settle();
    expect(byTestId(target, 'commands-settings-note').textContent).toContain('up to 900 seconds');
    click(buttonByText(byTestId(target, 'commands-settings-note'), 'Dismiss'));
    expect(absent(target, 'commands-settings-note')).toBe(true);
  });
});

describe('Web access', () => {
  it('saves one list as typed and leaves the other as it was', async () => {
    const { backend, target } = await screen();
    type(byTestId<HTMLTextAreaElement>(target, 'web-write-hosts'), 'a.example\n b.example ');
    await press(target, 'web-hosts-save');
    expect(backend.setWebSettings).toHaveBeenLastCalledWith({ ...web, write_hosts: ['a.example', 'b.example'] });
  });

  it('saves the search address with Enter, and nothing when it is empty', async () => {
    const { backend, target } = await screen();
    await press(target, 'web-search-searxng');
    const url = byTestId<HTMLInputElement>(target, 'web-search-url');
    const key = async (k: string): Promise<void> => {
      url.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
      await settle();
    };
    await key('Enter');
    type(url, 'https://search.example.org');
    await key('a');
    expect(backend.setWebSettings).not.toHaveBeenCalled();
    await key('Enter');
    expect(backend.setWebSettings).toHaveBeenLastCalledWith({ ...web, search_source: 'searxng', searxng_url: 'https://search.example.org' });
  });

  it('drops an address typed but never saved when DuckDuckGo is chosen again', async () => {
    const { backend, target } = await screen();
    await press(target, 'web-search-searxng');
    type(byTestId<HTMLInputElement>(target, 'web-search-url'), 'https://search.example.org');
    await press(target, 'web-search-duckduckgo');
    expect(backend.setWebSettings).not.toHaveBeenCalled();
    expect(absent(target, 'web-search-url')).toBe(true);
    expect(box(target, 'web-search-duckduckgo').checked).toBe(true);
    await press(target, 'web-search-searxng');
    expect(byTestId<HTMLInputElement>(target, 'web-search-url').value).toBe('');
  });
});

describe('Leaving Settings while a save runs', () => {
  it.each([
    ['the mode', 'setMode', 'mode-accept_edits', {}, 'web'],
    ['where searches go', 'setWebSettings', 'web-search-duckduckgo', {}, 'searx'],
  ] as const)('does no harm: %s', async (_name, method, id, over, start) => {
    const { backend, target, destroy } = await screen(over, start === 'searx' ? { ...web, search_source: 'searxng', searxng_url: 'https://search.example.org' } : web);
    let done: (v: unknown) => void = () => {};
    (backend[method] as Mock).mockReturnValueOnce(new Promise((resolve) => (done = resolve)));
    await press(target, id);
    destroy();
    done(method === 'setMode' ? 'accept_edits' : web);
    await settle();
    expect(target.textContent).toBe('');
  });
});
