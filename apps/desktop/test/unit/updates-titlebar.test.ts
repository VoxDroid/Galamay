// The updates block and the window's own title bar: what is said in each
// state, and that nothing is installed without being asked.
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import TitleBar from '../../src/lib/components/TitleBar.svelte';
import Updates from '../../src/screens/Updates.svelte';
import type { Snapshot, UpdateView } from '../../src/lib/types.ts';
import { buttonByText, byTestId, click, proc, render, row, settle, snapshot, started } from './helpers.ts';

const refused = { code: 'failed', message: 'GitHub did not answer.' };

async function updates(update: UpdateView, over: Partial<Snapshot> = {}) {
  const s = await started(snapshot(over));
  s.app.update = update;
  const shown = render(Updates, { app: s.app });
  await settle();
  return { ...s, ...shown };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

const offer: UpdateView = { state: 'available', version: '9.9.0', notes: '', by_hand: false };

describe('Updates', () => {
  it.each([
    [{ state: 'not_looked' }, 'has not looked', true],
    [{ state: 'looking' }, 'Asking GitHub', false],
    [{ state: 'newest' }, 'You have the newest version.', true],
    [{ state: 'downloading', version: '9.9.0', percent: null }, 'Downloading the update.', false],
    [{ state: 'downloading', version: '9.9.0', percent: 40 }, 'Downloading the update: 40 percent.', false],
    [{ state: 'installing', version: '9.9.0' }, 'closes now and opens again', false],
  ] as const)('say where things stand (%#)', async (update, words, canLook) => {
    const { target } = await updates(update);
    expect(byTestId(target, 'update-line').textContent).toContain(words);
    expect(absent(target, 'update-look')).toBe(!canLook);
    expect(absent(target, 'update-install')).toBe(true);
  });

  it('are looked for on a press, and say why when that did not start', async () => {
    const { backend, target } = await updates({ state: 'newest' });
    await press(byTestId(target, 'update-look'));
    expect(backend.lookForUpdate).toHaveBeenCalledTimes(1);
    expect(absent(target, 'update-error')).toBe(true);
    backend.lookForUpdate.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'update-look'));
    expect(byTestId(target, 'update-error').textContent).toContain(refused.message);
    await press(buttonByText(byTestId(target, 'update-error'), 'Dismiss'));
    expect(absent(target, 'update-error')).toBe(true);
  });

  it('say a failure once, not twice', async () => {
    const { app, backend, target } = await updates({ state: 'newest' });
    backend.lookForUpdate.mockImplementationOnce(() => {
      app.update = { state: 'failed', message: refused.message };
      // The app's own errors are plain objects.
      // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
      return Promise.reject(refused);
    });
    await press(byTestId(target, 'update-look'));
    expect(byTestId(target, 'update-failed').textContent).toContain(refused.message);
    expect(absent(target, 'update-error')).toBe(true);
  });

  it('are not installed when the question is cancelled, and say why installing did not start', async () => {
    const { app, backend, target } = await updates(offer);
    await press(byTestId(target, 'update-install'));
    expect(absent(target, 'update-stops')).toBe(true);
    await press(buttonByText(byTestId(target, 'update-confirm'), 'Cancel'));
    expect(backend.installUpdate).not.toHaveBeenCalled();
    await press(byTestId(target, 'update-install'));
    backend.installUpdate.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'update-confirm-yes'));
    expect(byTestId(target, 'update-error').textContent).toContain(refused.message);

    await press(byTestId(target, 'update-install'));
    backend.installUpdate.mockImplementationOnce(() => {
      app.update = { state: 'failed', message: 'Nothing was installed.' };
      // The app's own errors are plain objects.
      // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
      return Promise.reject(refused);
    });
    await press(byTestId(target, 'update-confirm-yes'));
    expect(byTestId(target, 'update-failed').textContent).toContain('Nothing was installed.');
    expect(absent(target, 'update-error')).toBe(true);
  });

  it('ask again when another version came while the question was open', async () => {
    const { app, backend, target } = await updates(offer);
    await press(byTestId(target, 'update-install'));
    app.update = { ...offer, version: '10.0.0' };
    flushSync();
    expect(absent(target, 'update-confirm')).toBe(true);
    expect(byTestId(target, 'update-install').textContent).toBe('Update to 10.0.0');
    expect(backend.installUpdate).not.toHaveBeenCalled();
  });

  it.each([
    [1, 0, '1 task still running.'],
    [0, 1, '1 program still running.'],
    [0, 2, '2 programs still running.'],
    [2, 1, '2 tasks and 1 program still running.'],
  ])('name what closing would stop (%i tasks, %i programs)', async (tasks, programs, words) => {
    const history = Array.from({ length: tasks }, (_, i) => row({ task: `t${String(i)}`, live: true, state: 'running' }));
    const processes = Array.from({ length: programs }, (_, i) => proc({ id: `p${String(i)}`, task: `x${String(i)}` }));
    const { target } = await updates(offer, { history, processes });
    await press(byTestId(target, 'update-install'));
    expect(byTestId(target, 'update-stops').textContent).toContain(words);
  });

  it('say when the download page could not be opened, and when the switch could not be saved', async () => {
    const byHand = await updates({ ...offer, by_hand: true });
    byHand.backend.openNewestRelease.mockRejectedValueOnce(refused);
    await press(byTestId(byHand.target, 'update-page'));
    expect(byTestId(byHand.target, 'update-error').textContent).toContain('The page could not be opened.');
    document.body.replaceChildren();

    const { backend, target } = await updates({ state: 'newest' });
    const box = byTestId<HTMLInputElement>(target, 'look-for-updates');
    backend.setLookForUpdates.mockRejectedValueOnce(refused);
    await press(box);
    expect(box.checked).toBe(true);
    expect(byTestId(target, 'update-error').textContent).toContain(refused.message);
  });
});

describe('The title bar', () => {
  const size = { width: window.outerWidth, height: window.outerHeight };
  const resize = (width: number, height: number): void => {
    Object.assign(window, { outerWidth: width, outerHeight: height });
    window.dispatchEvent(new Event('resize'));
    flushSync();
  };
  const bar = async (over: Partial<Snapshot> = {}) => {
    const s = await started(snapshot(over));
    const shown = render(TitleBar, { app: s.app, go: vi.fn() });
    await settle();
    return { ...s, ...shown };
  };
  const label = (t: ParentNode): string | null => byTestId(t, 'win-max').getAttribute('aria-label');

  afterEach(() => {
    Object.assign(window, { outerWidth: size.width, outerHeight: size.height });
    Reflect.deleteProperty(window.screen, 'availWidth');
    Reflect.deleteProperty(window.screen, 'availHeight');
    vi.restoreAllMocks();
  });

  it('says Restore while the window fills the screen, also when Windows filled it', async () => {
    Object.defineProperty(window.screen, 'availWidth', { value: 1920, configurable: true });
    Object.defineProperty(window.screen, 'availHeight', { value: 1040, configurable: true });
    const { target, destroy } = await bar();
    resize(800, 600);
    expect(label(target)).toBe('Maximize');
    resize(1920, 1040);
    expect(label(target)).toBe('Restore');
    resize(1920, 600);
    expect(label(target)).toBe('Maximize');
    const removed = vi.spyOn(window, 'removeEventListener');
    destroy();
    expect(removed).toHaveBeenCalledWith('resize', expect.any(Function));
  });

  it('fills the screen on a double click of the bar, not of a button', async () => {
    const { backend, target } = await bar();
    backend.windowControl.mockResolvedValue(true);
    byTestId(target, 'win-min').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    expect(backend.windowControl).not.toHaveBeenCalled();
    byTestId(target, 'titlebar').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    await settle();
    expect(backend.windowControl).toHaveBeenCalledWith('maximize');
    expect(label(target)).toBe('Restore');
  });

  it('does not move the window on the second press of a double click', async () => {
    const { backend, target } = await bar();
    byTestId(target, 'titlebar').dispatchEvent(new MouseEvent('pointerdown', { button: 0, detail: 2, bubbles: true }));
    expect(backend.windowControl).not.toHaveBeenCalled();
  });

  it('turns dark to light and light to dark, also when Windows chose', async () => {
    const { app, backend, target } = await bar();
    const toggle = async (): Promise<string | undefined> => {
      await press(byTestId(target, 'ink'));
      return backend.setLook.mock.calls.at(-1)?.[0].theme;
    };
    app.look = { ...app.look, theme: 'light' };
    expect(await toggle()).toBe('dark');
    expect(await toggle()).toBe('light');
    app.look = { ...app.look, theme: 'system' };
    expect(await toggle()).toBe('dark');
    vi.spyOn(window, 'matchMedia').mockImplementation((q: string) => ({ matches: q.includes('dark') }) as MediaQueryList);
    app.look = { ...app.look, theme: 'system' };
    expect(await toggle()).toBe('light');
  });

  it.each([
    [{ engine: { state: 'starting' as const } }, 'Starting'],
    [{ engine: { state: 'stopped' as const } }, 'Quitting'],
    [{}, 'Connected'],
    [{ status: null }, 'Not connected'],
    [{ engine: { state: 'failed' as const, kind: 'other' as const, message: 'No.', detail: '' }, status: null }, ''],
  ])('says how the connection stands (%#)', async (over, words) => {
    const { target } = await bar(over);
    expect(byTestId(target, 'connection').textContent.trim()).toBe(words);
  });
});
