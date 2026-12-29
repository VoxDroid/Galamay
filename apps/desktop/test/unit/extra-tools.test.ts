// Settings, "Extra tools", and the approval of a clipboard or screen call.
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import ExtraToolsSettings from '../../src/screens/ExtraToolsSettings.svelte';
import { ARM_DELAY_MS } from '../../src/lib/approval.ts';
import type { CallPreview } from '../../src/lib/types.ts';
import { showAll } from './setup.ts';
import { approval, byTestId, click, preview, render, row, settle, snapshot, started } from './helpers.ts';

const TASK = 't1';

function readAndWait(): void {
  showAll();
  flushSync();
  vi.advanceTimersByTime(ARM_DELAY_MS + 10);
  flushSync();
}

describe('Settings: Extra tools', () => {
  it('lists four groups, all off, and turns one on through the app', async () => {
    const { app, backend } = await started();
    const { target } = render(ExtraToolsSettings, { app });
    expect(byTestId(target, 'extra-tools-settings').querySelector('legend')?.textContent).toBe('Extra tools');
    for (const key of ['sys_info', 'sqlite', 'clipboard', 'screen']) {
      expect(byTestId<HTMLInputElement>(target, `extra-${key}`).checked).toBe(false);
    }
    click(byTestId(target, 'extra-clipboard'));
    await settle();
    expect(backend.setExtraTools).toHaveBeenLastCalledWith({ sys_info: false, sqlite: false, clipboard: true, screen: false });
    expect(byTestId<HTMLInputElement>(target, 'extra-clipboard').checked).toBe(true);
    expect(byTestId<HTMLInputElement>(target, 'extra-screen').checked).toBe(false);
  });

  it('says that the clipboard and the screen ask every time, and keeps the box as it was when saving fails', async () => {
    const { app, backend } = await started();
    const { target } = render(ExtraToolsSettings, { app });
    expect(byTestId(target, 'extra-clipboard-help').textContent).toContain('every time, in every mode');
    expect(byTestId(target, 'extra-screen-help').textContent).toContain('every time, in every mode');
    expect(byTestId(target, 'extra-screen-help').textContent).toContain('only the whole screen');
    backend.setExtraTools.mockRejectedValueOnce({ code: 'failed', message: 'The settings could not be saved.' });
    click(byTestId(target, 'extra-screen'));
    await settle();
    expect(byTestId<HTMLInputElement>(target, 'extra-screen').checked).toBe(false);
    expect(byTestId(target, 'extra-tools-error').textContent).toContain('The settings could not be saved.');
  });
});

const screenCall = (over: Partial<CallPreview> = {}): CallPreview =>
  preview({
    call_id: 'x1',
    tool: 'screen.capture',
    summary: 'Take a picture of screen 1',
    risk: 'external',
    reversible: false,
    reason: 'The picture goes to the AI.',
    effects: [],
    external: { server: 'Galamay', tool: 'screen.capture', arguments: '{"screen": 1}', complete: true, read_only: true, destructive: false },
    extra: {
      kind: 'screen',
      text_complete: true,
      choose_window: false,
      image: { mime: 'image/png', data: 'iVBORw0KGgo=', width: 1920, height: 1080, bytes: 2048, what: 'Screen 1' },
    },
    ...over,
  });

describe('Approval of clipboard and screen calls', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  async function setup(call: CallPreview) {
    const { app, backend } = await started(
      snapshot({ approvals: [approval(TASK, [call])], history: [row({ task: TASK, goal: 'Look', live: true, state: 'running' })] }),
    );
    app.screen = 'approvals';
    const { target } = render(ApprovalsScreen, { app });
    return { app, backend, target };
  }

  it('shows the picture that will be sent, its size, and no remember box', async () => {
    const { target } = await setup(screenCall());
    const img = byTestId<HTMLImageElement>(target, 'extra-image');
    expect(img.src.startsWith('data:image/png;base64,')).toBe(true);
    expect(byTestId(target, 'extra-image-facts').textContent).toContain('1920 by 1080 pixels');
    expect(target.querySelector('[data-testid="remember-task"]')).toBeNull();
    expect(target.querySelector('[data-testid="external-call"]')).toBeNull();
  });

  it('shows the clipboard text a read would hand over, and says when only the start is shown', async () => {
    const call = screenCall({
      tool: 'clipboard.read',
      summary: 'Read the clipboard',
      extra: { kind: 'clipboard_read', text: 'hello there', text_chars: 9000, text_complete: false, choose_window: false },
    });
    const { target } = await setup(call);
    expect(byTestId(target, 'extra-text').textContent).toBe('hello there');
    expect(byTestId(target, 'extra-text-cut').textContent).toContain('9,000 characters');
  });

  it('says plainly when the clipboard holds no text', async () => {
    const call = screenCall({
      tool: 'clipboard.read',
      extra: { kind: 'clipboard_read', text_chars: 0, text_complete: true, choose_window: false },
    });
    const { target } = await setup(call);
    expect(byTestId(target, 'extra-empty').textContent).toBe('The clipboard holds no text.');
  });

  it('keeps Allow locked for a window until the user picks one, then asks the engine to capture it', async () => {
    const call = screenCall({
      extra: { kind: 'screen', text_complete: true, choose_window: true },
    });
    const { app, backend, target } = await setup(call);
    backend.captureWindows.mockResolvedValue([
      { id: 7, title: 'Notes', app: 'editor' },
      { id: 9, title: 'Report', app: 'browser' },
    ]);
    readAndWait();
    expect(byTestId<HTMLButtonElement>(target, 'allow').disabled).toBe(true);
    expect(byTestId<HTMLButtonElement>(target, 'deny').disabled).toBe(false);
    expect(byTestId(target, 'window-hint').textContent).toContain('Choose a window');
    click(byTestId(target, 'windows-load'));
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    const options = target.querySelectorAll<HTMLInputElement>('[data-testid="window-option"]');
    expect(options.length).toBe(2);
    expect(byTestId<HTMLButtonElement>(target, 'window-choose').disabled).toBe(true);
    click(options[1] as Element);
    flushSync();
    click(byTestId(target, 'window-choose'));
    await vi.advanceTimersByTimeAsync(0);
    expect(backend.chooseWindow).toHaveBeenCalledWith(TASK, 'x1', 9);
    expect(app.busy.size).toBe(0);
  });
});
