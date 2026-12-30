// The ways the window seldom goes: an answer or a press that arrives after
// what it was aimed at is gone, a second press before the first one is drawn,
// words from a newer engine than the window knows, and a window without the
// parts it measures with.
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import Stage from '../../src/lib/components/Stage.svelte';
import ApprovalCall from '../../src/screens/ApprovalCall.svelte';
import CloseNotice from '../../src/screens/CloseNotice.svelte';
import ExtraCallView from '../../src/lib/components/ExtraCallView.svelte';
import HooksBlock from '../../src/screens/HooksBlock.svelte';
import ProcessesScreen from '../../src/screens/ProcessesScreen.svelte';
import QuitNotice from '../../src/screens/QuitNotice.svelte';
import SchedulesScreen from '../../src/screens/SchedulesScreen.svelte';
import ServersScreen from '../../src/screens/ServersScreen.svelte';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import SiteCheck from '../../src/lib/components/SiteCheck.svelte';
import { accessLabel } from '../../src/lib/access.ts';
import { readTexts } from '../../src/lib/language.ts';
import { allowedByText, modeInfo } from '../../src/lib/modes.ts';
import { Stage as Arm } from '../../src/lib/stage.ts';
import type { Stillness } from '../../src/lib/still.svelte.ts';
import { commandValues, splitShortened } from '../../src/lib/text.ts';
import type { AccessLevel, AllowedBy, ApprovalMode, SavedHook, WebSettings } from '../../src/lib/types.ts';
import { allByTestId, byTestId, chatLabel, click, preview, proc, render, settle, snapshot, started, status } from './helpers.ts';
import { showAll } from './setup.ts';
import { stillness } from './still-harness.svelte.ts';

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
const nothing = (): object => ({});

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

/** A promise the test settles when it says so. */
function later<T>(): { promise: Promise<T>; resolve: (v: T) => void } {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

// The setup puts its own observer in; a test may set another one, and it is put back.
const observer = globalThis.ResizeObserver;
const observe = (made: typeof ResizeObserver | undefined): void => {
  Object.assign(globalThis, { ResizeObserver: made });
};

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  observe(observer);
});

describe('Words from an engine newer than this window', () => {
  it('names an access level it does not know as the widest one, never as a narrower one', () => {
    expect(accessLabel('everything' as AccessLevel)).toBe(accessLabel('full'));
    expect(accessLabel('everything' as AccessLevel)).toBe('Full');
  });

  it('shows a mode it does not know as it is written', () => {
    expect(allowedByText({ by: 'mode', mode: 'yolo' } as unknown as AllowedBy)).toBe('Allowed without asking: yolo');
  });

  it('describes a mode it does not know as the one that asks', () => {
    expect(modeInfo('yolo' as ApprovalMode).value).toBe('manual');
  });
});

describe('The texts of a language', () => {
  it('fails with its code when the build has no file for it, so that English stays', async () => {
    await expect(readTexts('xx')).rejects.toThrow('no texts for xx');
    await expect(readTexts('de', {})).rejects.toThrow('no texts for de');
    expect(Object.keys(await readTexts('de')).length).toBeGreaterThan(0);
  });
});

describe('What is read apart from a text', () => {
  it('takes the length of a shortened path from its note', () => {
    expect(splitShortened('C:/a/long (shortened: 12,345 characters in full)')).toEqual({ path: 'C:/a/long', fullLength: '12,345' });
    expect(splitShortened('C:/a/short')).toEqual({ path: 'C:/a/short', fullLength: null });
  });

  it('finds the values a command asks for, each once, also beside stray braces', () => {
    expect(commandValues(['--in={file}', '{{mode}}', '{file}', '{a}b}', 'plain', '{Not}', '{}'])).toEqual(['file', 'mode', 'a']);
  });
});

describe('Buttons that must not be pressed while they move', () => {
  it('holds when there is no box yet to look at', () => {
    expect(stillness().holds()).toBe(true);
  });

  it('works without a ResizeObserver: it only cannot watch', () => {
    observe(undefined);
    const box = document.createElement('div');
    const still = stillness();
    expect(still.watch(box)).toBeUndefined();
    expect(still.holds()).toBe(true);
  });
});

describe('A second check of a page, pressed before the first is drawn', () => {
  it('asks the browser once and says nothing about the second', async () => {
    const s = await started();
    s.backend.probeChat.mockImplementation(() => new Promise(() => undefined));
    const one = render(SiteCheck, { app: s.app, tab: 1, place: 'detail' });
    const two = render(SiteCheck, { app: s.app, tab: 1, place: 'detail' });
    await settle();
    byTestId(one.target, 'site-check-run').click();
    byTestId(two.target, 'site-check-run').click();
    await settle();
    expect(s.backend.probeChat).toHaveBeenCalledTimes(1);
    expect(absent(two.target, 'site-check-error')).toBe(true);
  });
});

describe('The window to take a picture of', () => {
  const choose = preview({ extra: { kind: 'screen', text_complete: true, choose_window: true } });

  async function view() {
    const s = await started();
    const shown = render(ExtraCallView, { app: s.app, task: 't1', call: choose, end: nothing });
    await settle();
    return { ...s, ...shown };
  }

  it('is not sent before one is chosen, also when the locked button gets a press', async () => {
    const { target, backend } = await view();
    backend.captureWindows.mockResolvedValue([{ id: 7, app: 'Editor', title: 'notes.txt' }]);
    await press(byTestId(target, 'windows-load'));
    const button = byTestId<HTMLButtonElement>(target, 'window-choose');
    expect(button.disabled).toBe(true);
    button.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    await settle();
    expect(backend.chooseWindow).not.toHaveBeenCalled();
  });

  it('is the one last picked, and stays picked when the list arrives a second time', async () => {
    const { target, backend } = await view();
    const list = [
      { id: 7, app: 'Editor', title: 'notes.txt' },
      { id: 9, app: 'Browser', title: 'Mail' },
    ];
    const first = later<typeof list>();
    const second = later<typeof list>();
    backend.captureWindows.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    await settle();
    // Two presses before the list is there ask twice.
    byTestId(target, 'windows-load').click();
    byTestId(target, 'windows-load').click();
    first.resolve(list);
    await settle();
    await press(allByTestId(target, 'window-option')[0] as Element);
    await press(allByTestId(target, 'window-option')[1] as Element);
    second.resolve(list.map((w) => ({ ...w })));
    await settle();
    expect(allByTestId<HTMLInputElement>(target, 'window-option').map((o) => o.checked)).toEqual([false, true]);
    await press(byTestId(target, 'window-choose'));
    expect(backend.chooseWindow).toHaveBeenCalledWith('t1', 'c1', 9);
  });
});

describe('An answer given while "always allow this host" is being saved', () => {
  it('stands: the call is not allowed on top of it', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date', 'performance'] });
    const web: WebSettings = { enabled: true, allow_local: false, read_hosts: [], write_hosts: [], search_source: 'duckduckgo', searxng_url: '' };
    const call = preview({
      tool: 'web.fetch',
      risk: 'external',
      reversible: false,
      effects: [],
      external: {
        server: 'galamay.web',
        tool: 'fetch',
        arguments: JSON.stringify({ method: 'GET', url: 'https://docs.example.com/a' }, null, 2),
        complete: true,
        read_only: true,
        destructive: false,
      },
    });
    const { app, backend } = await started(snapshot({ approvals: [{ task: 't1', tab: 1, calls: [call] }] }));
    backend.webSettings.mockResolvedValue(web);
    await app.loadWebSettings();
    const still = { holds: () => true, moved: false } as unknown as Stillness;
    const { target } = render(ApprovalCall, { app, task: 't1', call, offer: undefined, row: null, still, onseen: nothing, answering: () => nothing });
    await settle();
    showAll();
    vi.advanceTimersByTime(2_000);
    flushSync();
    const saving = later<WebSettings>();
    backend.setWebSettings.mockReturnValueOnce(saving.promise);
    backend.decide.mockImplementation(() => new Promise(() => undefined));
    await press(byTestId(target, 'allow-host'));
    await press(byTestId(target, 'deny'));
    expect(backend.decide).toHaveBeenCalledTimes(1);
    saving.resolve({ ...web, read_hosts: ['docs.example.com'] });
    await settle();
    expect(backend.decide).toHaveBeenCalledTimes(1);
    expect(backend.decide.mock.calls[0]?.[0]).toMatchObject({ allow: false });
  });
});

describe('A question opened while a drawing had the focus', () => {
  function focusDrawing(): SVGElement {
    const drawing = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    drawing.setAttribute('tabindex', '0');
    document.body.appendChild(drawing);
    drawing.focus();
    expect(document.activeElement).toBe(drawing);
    return drawing;
  }

  it('takes the focus, and closing it gives the focus to nothing that is not a control', async () => {
    const { app } = await started();
    app.closeAsked = true;
    focusDrawing();
    const closing = render(CloseNotice, { app });
    await settle();
    expect(document.activeElement).toBe(byTestId(closing.target, 'close-hide'));
    await press(byTestId(closing.target, 'close-cancel'));
    expect(app.closeAsked).toBe(false);
    closing.destroy();
  });

  it('does the same for the question before quitting', async () => {
    const { app } = await started();
    app.quitAsked = true;
    focusDrawing();
    const quitting = render(QuitNotice, { app });
    await settle();
    expect(document.activeElement).toBe(byTestId(quitting.target, 'quit-cancel'));
    await press(byTestId(quitting.target, 'quit-cancel'));
    expect(app.quitAsked).toBe(false);
    quitting.destroy();
  });
});

describe('The settings', () => {
  it('take an answer to a mode switch that comes after the page was left: it only must not throw', async () => {
    const { app, backend } = await started(snapshot({ status: status({ mode: 'manual' }), approvals: [{ task: 't1', tab: 1, calls: [preview()] }] }));
    backend.modeWouldRun.mockResolvedValue(1);
    const shown = render(SettingsScreen, { app, part: 'privacy' });
    await settle();
    await press(byTestId(shown.target, 'mode-auto'));
    const answer = later<ApprovalMode>();
    backend.setMode.mockReturnValueOnce(answer.promise);
    await press(byTestId(shown.target, 'mode-confirm-yes'));
    shown.destroy();
    await settle();
    answer.resolve('auto');
    await settle();
    expect(app.mode).toBe('auto');
  });

  it('show an empty search address, and save nothing, while the web settings are still being read', async () => {
    const { app, backend } = await started();
    app.webSettings = null;
    const { target } = render(SettingsScreen, { app, part: 'privacy' });
    await settle();
    expect(byTestId<HTMLFieldSetElement>(target, 'web-settings').disabled).toBe(true);
    // The box is locked; a change that arrives all the same only opens the field.
    byTestId(target, 'web-search-searxng').dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
    expect(byTestId<HTMLInputElement>(target, 'web-search-url').value).toBe('');
    expect(backend.setWebSettings).not.toHaveBeenCalled();
  });
});

describe('A hook switched off while it was deleted elsewhere', () => {
  it('leaves the switch off, as there is no hook to be on', async () => {
    const one: SavedHook = { name: 'guard', when: 'before', tools: [], folder: null, program: '/opt/check', args: [], timeout_secs: 10, enabled: false };
    const { app, backend } = await started();
    backend.hooks.mockResolvedValueOnce({ hooks: [one], lost: null }).mockResolvedValue({ hooks: [], lost: null });
    const { target } = render(HooksBlock, { app });
    await settle();
    const box = byTestId<HTMLInputElement>(target, 'hook-on');
    const saving = later<undefined>();
    backend.setHooks.mockReturnValueOnce(saving.promise.then(() => Promise.reject(new Error('Nothing was saved.'))));
    await press(box);
    expect(backend.setHooks).toHaveBeenCalledWith([{ ...one, enabled: true }]);
    // The list is read again before the refusal arrives, and the hook is not in it.
    await app.loadHooks();
    saving.resolve(undefined);
    await settle();
    expect(box.checked).toBe(false);
    expect(absent(target, 'hook-row')).toBe(true);
  });
});

describe('A form that was closed', () => {
  it('saves nothing when its own submit still arrives', async () => {
    const { app, backend } = await started();
    const { target } = render(ServersScreen, { app });
    await settle();
    await press(byTestId(target, 'server-add'));
    const form = byTestId<HTMLFormElement>(target, 'server-form');
    await press(byTestId(target, 'server-cancel'));
    expect(absent(target, 'server-form')).toBe(true);
    form.dispatchEvent(new SubmitEvent('submit', { cancelable: true }));
    await settle();
    expect(backend.setMcpConfig).not.toHaveBeenCalled();
  });
});

describe('A scheduled message while the saved texts are still being read', () => {
  it('offers none, and cannot be saved with one', async () => {
    const { app, backend } = await started(snapshot({ chat_access: [{ chat: chatLabel(), access: 'full', own: false, plan: false, open: true }] }));
    backend.prompts.mockImplementation(() => new Promise(() => undefined));
    const { target } = render(SchedulesScreen, { app });
    await settle();
    await press(byTestId(target, 'schedule-add'));
    await press(byTestId(target, 'schedule-source-prompt'));
    const list = byTestId<HTMLSelectElement>(target, 'schedule-prompt');
    expect([...list.options].map((o) => o.value)).toEqual(['']);
    expect(byTestId<HTMLButtonElement>(target, 'schedule-save').disabled).toBe(true);
  });
});

describe('The arm over a page that is not there', () => {
  it('measures the place it holds the question at from the window itself', async () => {
    const hero = document.createElement('div');
    hero.setAttribute('data-hero', '');
    document.body.appendChild(hero);
    const call = preview();
    const { app } = await started(snapshot({ approvals: [{ task: 't1', tab: 1, calls: [call] }] }));
    observe(
      class {
        constructor(private readonly tell: () => void) {}
        observe(): void {
          this.tell();
        }
        unobserve(): void {}
        disconnect(): void {}
      } as unknown as typeof ResizeObserver,
    );
    // jsdom lays nothing out: the window is 1000 wide, its layer starts 30 down and the heading 130 down.
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1000);
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
      const top = this === hero ? 130 : this.matches('[data-testid="stage"]') ? 30 : 0;
      return { left: 0, top, width: 0, height: 0, right: 0, bottom: top, x: 0, y: top } as DOMRect;
    });
    const placed = vi.spyOn(Arm.prototype, 'settle');
    const { target } = render(Stage, { app, scrolled: 0, onopen: () => undefined });
    await settle();
    await settle();
    expect(byTestId(target, 'stage').querySelector('.tag')?.textContent).toContain('report.pdf');
    // Held 270 from the right edge, 40 under the top of the heading as the window measures it.
    expect(placed).toHaveBeenLastCalledWith({ kind: 'hold', x: 730, y: 140 }, true);
    hero.remove();
  });
});

describe('A failure the engine gave no words for', () => {
  it('is still said', async () => {
    const running = proc({ background: false });
    const { app, backend } = await started(snapshot({ processes: [running] }));
    backend.moreTime.mockRejectedValueOnce({ code: 'failed', message: '' });
    const { target } = render(ProcessesScreen, { app });
    await press(target.querySelector('.row-btn') as Element);
    await press(byTestId(target, 'process-more-time'));
    expect(byTestId(target, 'process-error').textContent).toContain('That did not work.');
  });
});
