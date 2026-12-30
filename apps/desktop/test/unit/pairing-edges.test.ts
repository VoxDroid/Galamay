// Pairing when something is refused or already under way: the code, the lock,
// unpairing and the name of a pairing.
import { flushSync } from 'svelte';
import { describe, expect, it } from 'vitest';
import PairingScreen from '../../src/screens/PairingScreen.svelte';
import type { PairingDetails, StatusView } from '../../src/lib/types.ts';
import { buttonByText, byTestId, click, render, settle, snapshot, started, status } from './helpers.ts';

const details: PairingDetails = { origin: 'chrome-extension://abcdefghijklmnopabcdefghijklmnop', name: 'Work laptop', paired_at: 0 };
const refused = { code: 'failed', message: 'That did not work.' };
const unpaired: Partial<StatusView> = { paired_origin: null, connected: false };

async function screen(over: Partial<StatusView> = {}) {
  const s = await started(snapshot({ status: status(over) }));
  const shown = render(PairingScreen, { app: s.app });
  await settle();
  return { ...s, ...shown };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

/** The failure without a test id: the alert that holds these words. */
const said = (t: ParentNode): boolean => (t.textContent ?? '').includes(refused.message);

describe('A code', () => {
  it('that could not be made or cancelled is said, and the words can be closed', async () => {
    const { backend, target } = await screen(unpaired);
    backend.startPairing.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'start-pairing'));
    expect(said(target)).toBe(true);
    expect(absent(target, 'pairing-code')).toBe(true);
    await press(buttonByText(target, 'Dismiss'));
    expect(said(target)).toBe(false);
    await press(byTestId(target, 'start-pairing'));
    backend.cancelPairing.mockRejectedValueOnce(refused);
    await press(buttonByText(target, 'Cancel pairing'));
    expect(said(target)).toBe(true);
    // The code still works, so it stays on screen.
    expect(absent(target, 'pairing-code')).toBe(false);
  });

  it('stays locked, and says why, when the lock could not be ended', async () => {
    const { backend, target } = await screen({ ...unpaired, pairing_lock: { remaining_secs: 60 } });
    backend.unlockPairing.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'pairing-unlock'));
    expect(said(target)).toBe(true);
    expect(byTestId<HTMLButtonElement>(target, 'start-pairing').disabled).toBe(true);
  });

  it('is not offered before the engine has said how it stands', async () => {
    const { app, target } = await screen(unpaired);
    app.status = null;
    flushSync();
    expect(target.textContent).toContain('Galamay is starting.');
    expect(absent(target, 'start-pairing')).toBe(true);
  });

  it('that paired is said to have paired this browser', async () => {
    const { app, target } = await screen();
    app.justPaired = 'chrome-extension://abcdefghijklmnopabcdefghijklmnop';
    flushSync();
    expect(byTestId(target, 'paired').textContent).toContain('Your browser is now paired with Galamay.');
  });
});

describe('Unpairing', () => {
  it('says why it failed and keeps the question', async () => {
    const { backend, target } = await screen();
    await press(byTestId(target, 'unpair'));
    backend.unpair.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'unpair-confirm-yes'));
    expect(said(target)).toBe(true);
    expect(absent(target, 'unpair-confirm')).toBe(false);
  });

  it('that already runs is not reported as a failure', async () => {
    const { app, backend, target } = await screen();
    await press(byTestId(target, 'unpair'));
    const yes = byTestId<HTMLButtonElement>(target, 'unpair-confirm-yes');
    app.busy.add('unpair');
    yes.click();
    await settle();
    expect(backend.unpair).not.toHaveBeenCalled();
    expect(absent(target, 'unpair-confirm')).toBe(false);
    expect(target.querySelector('[role=alert]')).toBeNull();
  });
});

describe("A pairing's name", () => {
  const named = { paired: details };
  const submit = async (t: ParentNode): Promise<void> => {
    await settle();
    byTestId<HTMLInputElement>(t, 'pairing-name-input').form?.requestSubmit();
    await settle();
  };

  it('stays in the form with the reason when it could not be saved', async () => {
    const { backend, target } = await screen(named);
    await press(byTestId(target, 'pairing-rename'));
    expect(byTestId<HTMLInputElement>(target, 'pairing-name-input').value).toBe('Work laptop');
    backend.renamePairing.mockRejectedValueOnce(refused);
    await submit(target);
    expect(byTestId(target, 'pairing-name-error').textContent).toContain(refused.message);
    expect(absent(target, 'pairing-name-input')).toBe(false);
    await press(buttonByText(byTestId(target, 'pairing-name-error'), 'Dismiss'));
    expect(absent(target, 'pairing-name-error')).toBe(true);
  });

  it('says why it could not be cleared', async () => {
    const { backend, target } = await screen(named);
    backend.renamePairing.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'pairing-name-clear'));
    expect(byTestId(target, 'pairing-name-error').textContent).toContain(refused.message);
    expect(byTestId(target, 'pairing-name-value').textContent).toBe('Work laptop');
  });

  it('that is being saved already is not saved twice, and no failure is shown', async () => {
    const { app, backend, target } = await screen(named);
    const clear = byTestId<HTMLButtonElement>(target, 'pairing-name-clear');
    app.busy.add('rename-pairing');
    clear.click();
    await settle();
    expect(backend.renamePairing).not.toHaveBeenCalled();
    expect(absent(target, 'pairing-name-error')).toBe(true);

    app.busy.delete('rename-pairing');
    await press(byTestId(target, 'pairing-rename'));
    const form = byTestId<HTMLInputElement>(target, 'pairing-name-input').form;
    app.busy.add('rename-pairing');
    form?.requestSubmit();
    await settle();
    expect(backend.renamePairing).not.toHaveBeenCalled();
    expect(absent(target, 'pairing-name-input')).toBe(false);
    expect(absent(target, 'pairing-name-error')).toBe(true);
  });
});

describe('The project page', () => {
  it('that could not be opened is said, and the words can be closed', async () => {
    const { backend, target } = await screen(unpaired);
    backend.openProjectPage.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'pairing-project-page'));
    expect(byTestId(target, 'pairing-page-error').textContent).toContain(refused.message);
    await press(buttonByText(byTestId(target, 'pairing-page-error'), 'Dismiss'));
    expect(absent(target, 'pairing-page-error')).toBe(true);
    await press(byTestId(target, 'pairing-project-page'));
    expect(absent(target, 'pairing-page-error')).toBe(true);
  });
});

describe('An extension older than the app', () => {
  const at = async (folder: string | null, browser?: string) => {
    const s = await started(
      snapshot({ app_version: '1.2.0', extension_folder: folder, status: status({ paired: browser ? { ...details, client: { browser } } : details }) } as never),
    );
    const { target } = render(PairingScreen, { app: s.app });
    await settle();
    return { ...s, target };
  };

  it('opens the steps for the app\u2019s folder, or offers the download where there is none', async () => {
    const chrome = await at('C:/data/browser-extension', 'chrome');
    expect(byTestId<HTMLDetailsElement>(chrome.target, 'extension-load').open).toBe(true);
    expect(absent(chrome.target, 'extension-get')).toBe(true);
    for (const [folder, browser] of [['C:/data/browser-extension', 'firefox'], [null, 'chrome']] as const) {
      const { target, backend } = await at(folder, browser);
      expect(absent(target, 'extension-load')).toBe(true);
      expect(byTestId(target, 'extension-get').textContent.includes('.xpi')).toBe(browser === 'firefox');
      await press(buttonByText(target, 'Get the extension'));
      expect(backend.openProjectPage).toHaveBeenCalled();
    }
  });
});
