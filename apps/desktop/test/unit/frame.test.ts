// The window's frame: the menu, the keys, the mode in the title bar, and one button that stops everything.
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import App from '../../src/App.svelte';
import type { AppState } from '../../src/lib/state.svelte.ts';
import type { Snapshot } from '../../src/lib/types.ts';
import { SETTINGS_PLACES, menuFor, placeName, placeOf } from '../../src/lib/places.ts';
import { approval, buttonByText, byTestId, click, preview, proc, render, row, scope, settle, snapshot, started, status, todoList, type FakeBackend, type Mounted } from './helpers.ts';

const refused = { code: 'failed', message: 'It could not be done.' };
let open: Mounted | null = null;
afterEach(() => {
  open?.destroy();
  open = null;
  document.body.replaceChildren();
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 });
});

async function frame(snap: Partial<Snapshot> = {}): Promise<{ app: AppState; backend: FakeBackend; target: HTMLElement }> {
  const { app, backend } = await started(snapshot({ scopes: [scope()], history: [row()], ...snap }));
  open = render(App, { app });
  await settle();
  return { app, backend, target: open.target };
}

const bypass = { status: status({ mode: 'bypass' }) };
const places = (t: ParentNode): string[] => [...t.querySelectorAll<HTMLElement>('.place')].map((b) => b.dataset['place'] as string);
const key = (k: string, over: KeyboardEventInit = {}): void => {
  (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...over }));
  flushSync();
};

describe('The menu', () => {
  it('has a place for what runs and for tools, and none for questions nobody is asked', async () => {
    const { app, target } = await frame(bypass);
    expect(places(target)).toEqual(['status', 'processes', 'history', 'folders', 'servers', 'settings']);
    app.screen = 'approvals';
    flushSync();
    expect(places(target)).toContain('approvals');
  });

  it('keeps Approvals while the mode asks, or is not known', () => {
    for (const mode of ['manual', 'accept_edits', 'auto', null] as const) {
      expect(menuFor(mode, 'status').map((p) => p.id)).toEqual(['status', 'processes', 'history', 'folders', 'servers', 'approvals', 'settings']);
    }
    expect(placeName('approvals')).toBe('Approvals');
    expect(placeName('servers')).toBe('Tools');
  });

  it('opens its places by the numbers in their order', async () => {
    const { app } = await frame(bypass);
    for (const [n, screen] of [['2', 'processes'], ['3', 'history'], ['4', 'folders'], ['5', 'servers'], ['6', 'settings'], ['7', 'approvals'], ['1', 'status']] as const) {
      key(n, { ctrlKey: true });
      expect(app.screen, n).toBe(screen);
    }
  });

  it('marks the place a page behind it belongs to, and leads back there', async () => {
    const { app, target } = await frame();
    for (const [screen, place, name] of [['schedules', 'processes', 'Running'], ['skills', 'servers', 'Tools'], ['about', 'settings', 'Settings']] as const) {
      expect(placeOf(screen)).toBe(place);
      app.screen = screen;
      flushSync();
      expect(target.querySelector('.place[aria-current="page"]')?.getAttribute('data-place')).toBe(place);
      expect(byTestId(target, 'back').textContent.trim()).toBe(name);
      click(byTestId(target, 'back'));
      expect(app.screen).toBe(place);
      expect(target.querySelector('[data-testid="back"]')).toBeNull();
    }
    expect(SETTINGS_PLACES.map((p) => p.label)).toEqual(['General', 'Browser', 'Permissions', 'Advanced', 'Help', 'About']);
  });

  it('counts the programs that run on their own place', async () => {
    const { target } = await frame({ processes: [proc()] });
    expect(byTestId(target, 'tab-processes').contains(byTestId(target, 'menu-running'))).toBe(true);
  });

  it('shows its glyphs alone in a narrow window, with the names under the pointer', async () => {
    const { target } = await frame();
    expect(byTestId(target, 'tab-history').title).toBe('');
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 720 });
    window.dispatchEvent(new Event('resize'));
    flushSync();
    expect(byTestId(target, 'tab-history').title).toBe('History');
    expect(byTestId(target, 'tab-history').textContent).toContain('History');
    expect(target.querySelector('.rail.narrow')).not.toBeNull();
  });
});

describe('A new question is told', () => {
  it('in a place that is always there', async () => {
    const { app, target } = await frame();
    expect(byTestId(target, 'told').textContent).toBe('');
    app.approvals = [approval('t1', [preview()])];
    flushSync();
    expect(byTestId(target, 'told').textContent).toBe('A request needs your answer.');
  });

  it('and nothing is said again as they are answered', async () => {
    const { app, target } = await frame();
    const now = (n: number): string => {
      app.approvals = n === 0 ? [] : [approval('t1', Array.from({ length: n }, (_, i) => preview({ call_id: `c${String(i)}` })))];
      flushSync();
      return byTestId(target, 'told').textContent;
    };
    expect(now(2)).toBe('2 requests need your answer.');
    expect(now(1)).toBe('');
    expect(now(2)).toBe('2 requests need your answer.');
    expect(now(0)).toBe('');
  });
});

describe('Stop everything', () => {
  it('is there while something goes on, on every page', async () => {
    const { app, backend, target } = await frame({ ...bypass, history: [row({ live: true, state: 'running' })], todo_lists: [todoList()] });
    app.screen = 'folders';
    flushSync();
    click(byTestId(target, 'stop-all'));
    await settle();
    expect(backend.stopAll).toHaveBeenCalledTimes(1);
    backend.stopAll.mockRejectedValueOnce(refused);
    click(byTestId(target, 'stop-all'));
    await settle();
    expect(app.notices.map((n) => n.text)).toEqual(['It could not be done.']);
    open?.destroy();
    const quiet = await frame();
    expect(quiet.target.querySelector('[data-testid="stop-all"]')).toBeNull();
    open?.destroy();
    const left = await frame({ processes: [proc()] });
    expect(left.target.querySelector('[data-testid="stop-all"]')).not.toBeNull();
  });

  it('does not repeat itself while it is at it', async () => {
    const { app, backend, target } = await frame({ processes: [proc()] });
    backend.stopAll.mockRejectedValueOnce({ code: 'busy', message: 'At it.' });
    click(byTestId(target, 'stop-all'));
    await settle();
    expect(app.notices).toEqual([]);
  });

  it('is not in the way of moving the window by its bar', async () => {
    const { backend, target } = await frame({ processes: [proc()] });
    const down = (el: Element): void => void el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, detail: 1 }));
    down(target.querySelector('.mode') as Element);
    down(byTestId(target, 'stop-all'));
    expect(backend.windowControl).not.toHaveBeenCalled();
    down(byTestId(target, 'titlebar'));
    expect(backend.windowControl).toHaveBeenCalledWith('drag');
  });

  it('leads to the browser from the word that says whether it is connected', async () => {
    const { app, target } = await frame();
    click(byTestId(target, 'connection'));
    expect(app.screen).toBe('pairing');
  });
});

describe('The mode in the title bar', () => {
  const button = (t: ParentNode): HTMLElement => byTestId(t, 'mode-button');
  const menu = (t: ParentNode): Element | null => t.querySelector('[data-testid="mode-menu"]');

  it('says the mode in a word and changes it with one more click', async () => {
    const { backend, target } = await frame(bypass);
    expect(button(target).textContent.trim()).toBe('Bypass');
    click(button(target));
    await settle();
    expect(document.activeElement).toBe(byTestId(target, 'mode-pick-bypass'));
    click(byTestId(target, 'mode-pick-manual'));
    await settle();
    expect(backend.setMode).toHaveBeenCalledWith('manual');
    expect(button(target).textContent.trim()).toBe('Manual');
    expect(menu(target)).toBeNull();
    expect(document.activeElement).toBe(button(target));
    click(button(target));
    await settle();
    click(byTestId(target, 'mode-pick-bypass'));
    await settle();
    expect(backend.setMode).toHaveBeenLastCalledWith('bypass');
  });

  it('is worked with the keys', async () => {
    const { backend, target } = await frame(bypass);
    button(target).focus();
    key('ArrowDown');
    expect(menu(target)).toBeNull();
    click(button(target));
    await settle();
    key('ArrowDown');
    expect(document.activeElement).toBe(byTestId(target, 'mode-pick-auto'));
    key('ArrowUp');
    key('ArrowUp');
    expect(document.activeElement).toBe(byTestId(target, 'mode-pick-manual'));
    key('a');
    expect(menu(target)).not.toBeNull();
    key('Escape');
    await settle();
    expect(menu(target)).toBeNull();
    expect(document.activeElement).toBe(button(target));
    expect(backend.setMode).not.toHaveBeenCalled();
  });

  it('closes when it is left, and changes nothing', async () => {
    const { backend, target } = await frame(bypass);
    const again = async (): Promise<void> => {
      click(button(target));
      await settle();
      expect(menu(target)).not.toBeNull();
    };
    await again();
    byTestId(target, 'mode-pick-auto').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    flushSync();
    expect(menu(target)).not.toBeNull();
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    flushSync();
    expect(menu(target)).toBeNull();
    await again();
    byTestId(target, 'mode-pick-auto').focus();
    expect(menu(target)).not.toBeNull();
    byTestId(target, 'connection').focus();
    flushSync();
    expect(menu(target)).toBeNull();
    await again();
    click(button(target));
    expect(menu(target)).toBeNull();
    await again();
    click(byTestId(target, 'mode-pick-bypass'));
    await settle();
    expect(menu(target)).toBeNull();
    expect(backend.setMode).not.toHaveBeenCalled();
  });

  it('says in the menu when the mode could not be changed', async () => {
    const { backend, target } = await frame(bypass);
    backend.setMode.mockRejectedValueOnce(refused);
    click(button(target));
    await settle();
    click(byTestId(target, 'mode-pick-auto'));
    await settle();
    expect(byTestId(target, 'mode-menu-error').textContent).toContain('It could not be done.');
    expect(button(target).textContent.trim()).toBe('Bypass');
  });

  it('asks first while changes wait, since they would run at once', async () => {
    const { backend, target } = await frame({ approvals: [approval('t1', [preview()])] });
    backend.modeWouldRun.mockResolvedValue(1);
    click(button(target));
    await settle();
    click(byTestId(target, 'mode-pick-bypass'));
    await settle();
    expect(backend.setMode).not.toHaveBeenCalled();
    expect(byTestId(target, 'mode-confirm')).toBeTruthy();
    byTestId(target, 'mode-confirm').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, detail: 1 }));
    expect(backend.windowControl).not.toHaveBeenCalled();
    click(buttonByText(byTestId(target, 'mode-confirm'), 'Cancel'));
    await settle();
    expect(target.querySelector('[data-testid="mode-confirm"]')).toBeNull();
    expect(document.activeElement).toBe(button(target));
  });

  it('is not there before the engine says which it is', async () => {
    const { target } = await frame({ status: null });
    expect(target.querySelector('[data-testid="mode-button"]')).toBeNull();
  });
});

describe('Ways into a page', () => {
  it('takes a dropped folder to Folders, unless a question about closing is open', async () => {
    const { app, backend } = await frame();
    backend.emit({ kind: 'dropped', path: 'C:/Users/me/New' });
    expect([app.screen, app.droppedFolder]).toEqual(['folders', 'C:/Users/me/New']);
    app.droppedFolder = null;
    app.closeAsked = true;
    backend.emit({ kind: 'dropped', path: 'C:/x' });
    expect(app.droppedFolder).toBeNull();
  });

  it('keeps the list an ended task left, and goes without one it cannot read', async () => {
    const { app, backend } = await frame();
    backend.taskTodo.mockResolvedValueOnce(todoList());
    await app.loadTaskTodo('t1');
    expect(app.taskTodos['t1']?.items).toHaveLength(3);
    backend.taskTodo.mockRejectedValueOnce(refused);
    await app.loadTaskTodo('t2');
    expect('t2' in app.taskTodos).toBe(false);
  });
});

describe('The keyboard', () => {
  it('Escape closes the form the focus is in, and nothing elsewhere', async () => {
    const { app, target } = await frame();
    app.screen = 'schedules';
    await settle();
    const form = document.createElement('form');
    const cancel = Object.assign(document.createElement('button'), { type: 'button' });
    cancel.dataset['cancel'] = '';
    let closed = 0;
    cancel.addEventListener('click', () => closed++);
    form.append(document.createElement('input'), cancel);
    target.querySelector('main')?.append(form);
    const escape = (at: EventTarget): boolean => at.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    escape(form.querySelector('input') as Element);
    expect(closed).toBe(1);
    escape(target.querySelector('main') as Element);
    escape(window);
    expect(closed).toBe(1);
  });

  it('changes no page behind a question', async () => {
    const { app } = await frame();
    const asked = document.createElement('div');
    asked.setAttribute('aria-modal', 'true');
    document.body.append(asked);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '3', ctrlKey: true }));
    expect(app.screen).toBe('status');
    asked.remove();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '3', ctrlKey: true }));
    expect(app.screen).toBe('history');
  });

  it('an arrow key only moves along the approval modes; it never sets one', async () => {
    const { app, backend, target } = await frame();
    app.screen = 'privacy';
    await settle();
    const radio = (m: string): HTMLInputElement => byTestId<HTMLInputElement>(target, `mode-${m}`);
    const press = (m: string, k: string): boolean => radio(m).dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
    const order = ['manual', 'accept_edits', 'auto', 'bypass'];
    radio('manual').focus();
    for (const [from, k, to] of [['manual', 'ArrowDown', 1], ['accept_edits', 'ArrowRight', 2], ['auto', 'ArrowUp', 1], ['manual', 'ArrowLeft', 3]] as const) {
      expect(press(from, k)).toBe(false);
      expect(document.activeElement).toBe(radio(order[to] as string));
    }
    expect(press('manual', 'Tab')).toBe(true);
    expect(backend.setMode).not.toHaveBeenCalled();
  });
});
