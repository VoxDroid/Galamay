// The setup: one page, the code already there, and what Galamay does without asking said once.
import { modeInfo } from '../../src/lib/modes.ts';
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import SetupPanel from '../../src/screens/SetupPanel.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import type { AppState } from '../../src/lib/state.svelte.ts';
import type { StatusView } from '../../src/lib/types.ts';
import { buttonByText, byTestId, click, render, scope, settle, snapshot, started, status, type FakeBackend, type Mounted } from './helpers.ts';

const refused = { code: 'failed', message: 'It could not be done.' };
const fresh = (over: Partial<StatusView> = {}): StatusView => status({ connected: false, paired_origin: null, ext_version: null, mode: 'bypass', ...over });

let open: Mounted | null = null;
let hidden = false;
afterEach(() => {
  open?.destroy();
  open = null;
  hidden = false;
  document.body.replaceChildren();
  vi.useRealTimers();
});
Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });

/** The setup over a backend whose status is what the last code made it. */
async function setup(over: Partial<StatusView> = {}, before?: (b: FakeBackend, app: AppState) => void): Promise<{ app: AppState; backend: FakeBackend; target: HTMLElement }> {
  const { app, backend } = await started(snapshot({ status: fresh(over) }));
  before?.(backend, app);
  open = render(StatusScreen, { app, go: vi.fn() });
  await settle();
  return { app, backend, target: open.target };
}
const has = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) !== null;

describe('The code', () => {
  it('is there without a button', async () => {
    const { target, backend } = await setup();
    expect(byTestId(target, 'status-headline').textContent).toBe('Connect your browser');
    expect(byTestId(target, 'setup-extension').dataset['done']).toBe('false');
    expect(backend.startPairing).toHaveBeenCalledTimes(1);
    expect(byTestId(target, 'setup-code').textContent.replace(/\s/g, '')).toBe('482913');
    expect(byTestId(target, 'setup-code').getAttribute('aria-label')).toContain('4 8 2 9 1 3');
  });

  it('is followed by a new one when its time is over, as long as somebody may be looking', async () => {
    const { target, backend, app } = await setup({ pairing: { code: '111222', expires_in_ms: 1, lifetime_ms: 120_000 } });
    await vi.waitFor(() => expect(backend.startPairing).toHaveBeenCalledTimes(1), { timeout: 3000 });
    await settle();
    expect(byTestId(target, 'setup-code').textContent.replace(/\s/g, '')).toBe('482913');
    hidden = true;
    document.dispatchEvent(new Event('visibilitychange'));
    app.pairingExpired();
    await settle();
    expect(backend.startPairing).toHaveBeenCalledTimes(1);
    expect(has(target, 'code-again')).toBe(true);
    hidden = false;
    document.dispatchEvent(new Event('visibilitychange'));
    await settle();
    expect(backend.startPairing).toHaveBeenCalledTimes(2);
  });

  it('stops coming by itself after half an hour', async () => {
    const { target, backend, app } = await setup();
    for (let i = 0; i < 20; i += 1) {
      app.pairingExpired();
      await settle();
    }
    expect(backend.startPairing).toHaveBeenCalledTimes(15);
    click(byTestId(target, 'code-again'));
    await settle();
    expect(backend.startPairing).toHaveBeenCalledTimes(16);
    expect(has(target, 'setup-code')).toBe(true);
  });

  it('does not come back by itself after wrong tries: a person decides', async () => {
    const { target, backend, app } = await setup({}, (_b, a) => {
      a.pairingClosed = { cause: 'attempts', reason: 'Five tries were wrong.' };
    });
    expect(backend.startPairing).not.toHaveBeenCalled();
    expect(byTestId(target, 'code-ended').textContent.trim()).not.toBe('');
    click(byTestId(target, 'code-again'));
    await settle();
    expect(backend.startPairing).toHaveBeenCalledTimes(1);
    expect(app.status?.pairing?.code).toBe('482913');
  });

  it('says that wrong codes locked it, and lets their owner go on', async () => {
    const { target, backend } = await setup({ pairing_lock: { remaining_secs: 60 } });
    expect(byTestId(target, 'code-locked').textContent).toContain('Too many wrong codes');
    expect(backend.startPairing).not.toHaveBeenCalled();
    backend.unlockPairing.mockRejectedValueOnce(refused);
    click(byTestId(target, 'code-unlock'));
    await settle();
    expect(byTestId(target, 'code-error').textContent).toContain('It could not be done.');
    click(byTestId(target, 'code-unlock'));
    await settle();
    expect(backend.unlockPairing).toHaveBeenCalledTimes(2);
  });

  it('counts the lock down while it holds', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'performance'] });
    const { target } = await setup({ pairing_lock: { remaining_secs: 60 } });
    expect(byTestId(target, 'code-locked').textContent).toContain('1:00');
    vi.advanceTimersByTime(5000);
    flushSync();
    expect(byTestId(target, 'code-locked').textContent).toContain('0:55');
  });

  it('goes on when the lock ran out', async () => {
    const { backend } = await setup({ pairing_lock: { remaining_secs: 0 } });
    await vi.waitFor(() => expect(backend.startPairing).toHaveBeenCalled(), { timeout: 3000 });
  });

  it('does not try again and again when it fails', async () => {
    const { target, backend } = await setup({}, (b) => b.startPairing.mockRejectedValueOnce(refused));
    expect(backend.startPairing).toHaveBeenCalledTimes(1);
    click(buttonByText(byTestId(target, 'code-error'), 'Dismiss'));
    await settle();
    expect(backend.startPairing).toHaveBeenCalledTimes(2);
    expect(has(target, 'setup-code')).toBe(true);
  });
});

describe('The steps', () => {
  it('leads to the extension', async () => {
    const { target, backend } = await setup();
    click(byTestId(target, 'setup-get'));
    await settle();
    expect(backend.openNewestRelease).toHaveBeenCalled();
    backend.openNewestRelease.mockRejectedValueOnce(refused);
    click(byTestId(target, 'setup-get'));
    await settle();
    expect(byTestId(target, 'setup-error').textContent).toContain('It could not be done.');
    click(buttonByText(byTestId(target, 'setup-error'), 'Dismiss'));
    expect(has(target, 'setup-error')).toBe(false);
  });

  it('asks for a folder once the browser is there and Galamay made none', async () => {
    const { target, backend } = await setup({ connected: true, paired_origin: 'chrome-extension://x' });
    expect(byTestId(target, 'status-headline').textContent).toBe('One more thing: a folder');
    expect(byTestId(target, 'setup-extension').dataset['done']).toBe('true');
    expect(has(target, 'setup-code')).toBe(false);
    const press = async (): Promise<void> => {
      click(byTestId(target, 'setup-choose'));
      await settle();
    };
    await press();
    expect(backend.addFolder).not.toHaveBeenCalled();
    backend.pickFolder.mockRejectedValueOnce({ code: 'busy', message: 'Already open.' });
    await press();
    expect(has(target, 'setup-error')).toBe(false);
    backend.pickFolder.mockRejectedValueOnce(refused);
    await press();
    expect(byTestId(target, 'setup-error').textContent).toContain('It could not be done.');
    backend.pickFolder.mockResolvedValue('C:/Users/me/Work');
    backend.addFolder.mockRejectedValueOnce({ code: 'refused', message: 'That is a whole drive.' });
    await press();
    expect(byTestId(target, 'setup-error').textContent).toContain('That is a whole drive.');
    await press();
    expect(backend.addFolder).toHaveBeenLastCalledWith('C:/Users/me/Work', 'read_write');
    expect(has(target, 'setup-error')).toBe(false);
  });

  it('shows the folder that is there while the browser is not', async () => {
    const { app, target } = await setup();
    app.scopes = [scope({ path: 'C:/Users/me/Galamay' })];
    flushSync();
    expect(byTestId(target, 'setup-folder').dataset['done']).toBe('true');
    expect(byTestId(target, 'setup-folder').textContent).toContain('Galamay');
  });
});

describe('What happens without asking', () => {
  it('is not claimed while the engine does not say which mode holds', async () => {
    const { app } = await started(snapshot({ status: null }));
    open = render(SetupPanel, { app });
    expect(has(open.target, 'setup')).toBe(true);
    expect(has(open.target, 'setup-mode')).toBe(false);
  });

  it('is said beside the way to change it, both ways', async () => {
    const { target, backend, app } = await setup();
    expect(byTestId(target, 'setup-mode').textContent).toContain('works without asking you first');
    expect(byTestId(target, 'setup-mode').textContent).toContain('Commands cannot');
    click(byTestId(target, 'setup-ask'));
    await settle();
    expect(app.mode).toBe('manual');
    expect(byTestId(target, 'setup-mode').textContent).toContain(modeInfo('manual').short);
    // What Auto lets go ahead is not said to ask.
    if (app.status) app.status = { ...app.status, mode: 'auto' };
    await settle();
    expect(byTestId(target, 'setup-mode').textContent).toContain(modeInfo('auto').short);
    backend.setMode.mockRejectedValueOnce(refused);
    click(byTestId(target, 'setup-open'));
    await settle();
    expect(byTestId(target, 'setup-error').textContent).toContain('It could not be done.');
    click(byTestId(target, 'setup-open'));
    await settle();
    expect(app.mode).toBe('bypass');
  });
});
