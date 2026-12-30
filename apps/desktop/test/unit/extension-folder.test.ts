// The extension's folder on the setup page and in Settings, Browser.
import { afterEach, describe, expect, it, vi } from 'vitest';
import PairingScreen from '../../src/screens/PairingScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import type { Snapshot, StatusView } from '../../src/lib/types.ts';
import { buttonByText, byTestId, click, render, settle, snapshot, started, status, type Mounted } from './helpers.ts';

const FOLDER = '/home/u/data/browser-extension';
const PROBLEM = 'Galamay could not write the browser extension’s folder.';
const unpaired = (): StatusView => status({ connected: false, paired_origin: null, ext_version: null, mode: 'bypass' });

let open: Mounted | null = null;
afterEach(() => {
  open?.destroy();
  open = null;
  document.body.replaceChildren();
  Reflect.deleteProperty(navigator, 'clipboard');
});

async function show(screen: 'setup' | 'browser', over: Partial<Snapshot>) {
  const { app, backend } = await started(snapshot({ status: unpaired(), ...over }));
  open = screen === 'setup' ? render(StatusScreen, { app, go: vi.fn() }) : render(PairingScreen, { app });
  await settle();
  return { app, backend, target: open.target };
}
const has = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) !== null;

describe('The setup with the app’s folder', () => {
  it('is three lines: the address to copy, developer mode, and the folder', async () => {
    const written = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: written } });
    const { target, backend } = await show('setup', { extension_folder: FOLDER });
    const list = byTestId(target, 'extension-folder');
    expect(list.querySelectorAll(':scope > li')).toHaveLength(3);
    expect(list.textContent).toContain('chrome://extensions');
    expect(list.textContent).toContain(FOLDER);
    click(byTestId(target, 'extension-page-copy'));
    click(byTestId(target, 'extension-folder-copy'));
    await settle();
    expect(written.mock.calls).toEqual([['chrome://extensions'], [FOLDER]]);

    click(byTestId(target, 'extension-folder-show'));
    await settle();
    expect(backend.openExtensionFolder).toHaveBeenCalledWith();
    backend.openExtensionFolder.mockRejectedValueOnce({ code: 'failed', message: 'It could not be done.' });
    click(byTestId(target, 'extension-folder-show'));
    await settle();
    expect(byTestId(target, 'extension-folder-error').textContent).toContain('It could not be done.');
    click(buttonByText(byTestId(target, 'extension-folder-error'), 'Dismiss'));
    await settle();
    expect(has(target, 'extension-folder-error')).toBe(false);

    // Firefox keeps the download, folded away.
    const firefox = byTestId(target, 'setup-firefox').closest('details');
    expect(firefox?.open).toBe(false);
    click(byTestId(target, 'setup-get'));
    await settle();
    expect(backend.openNewestRelease).toHaveBeenCalled();
    expect(has(target, 'setup-how')).toBe(false);
  });

  it('is today’s content without a folder, with what went wrong', async () => {
    const { target } = await show('setup', { extension_problem: PROBLEM });
    expect(has(target, 'extension-folder')).toBe(false);
    expect(has(target, 'setup-how')).toBe(true);
    expect(byTestId(target, 'extension-problem').textContent).toBe(PROBLEM);
  });
});

describe('Settings, Browser', () => {
  it('leads to the folder before pairing, in place of the download', async () => {
    const { target } = await show('browser', { extension_folder: FOLDER });
    expect(has(target, 'extension-folder')).toBe(true);
    expect(has(target, 'pairing-project-page')).toBe(false);
    expect(has(target, 'extension-load')).toBe(false);
    expect(has(target, 'extension-problem')).toBe(false);
  });

  it('keeps the download without one, and says why', async () => {
    const { target } = await show('browser', { extension_problem: PROBLEM });
    expect(has(target, 'extension-folder')).toBe(false);
    expect(has(target, 'pairing-project-page')).toBe(true);
    expect(byTestId(target, 'extension-problem').textContent).toBe(PROBLEM);
  });

  it('keeps it folded for a paired browser that was loaded from a downloaded folder', async () => {
    const { target } = await show('browser', { extension_folder: FOLDER, status: status({}) });
    const folded = byTestId(target, 'extension-load');
    expect(folded.textContent).toContain('pair again');
    expect(folded.textContent).toContain(FOLDER);
  });
});
