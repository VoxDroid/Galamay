// The window as a whole, the Look page, the question before quitting, and a
// task opened in History: what is left when something does not go to plan.
import { flushSync } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import App from '../../src/App.svelte';
import LookScreen from '../../src/screens/LookScreen.svelte';
import QuitNotice from '../../src/screens/QuitNotice.svelte';
import TaskDetail from '../../src/screens/TaskDetail.svelte';
import { AppState } from '../../src/lib/state.svelte.ts';
import type { HistoryRow, Snapshot } from '../../src/lib/types.ts';
import { allByTestId, approval, buttonByText, byTestId, chatLabel, click, entry, fakeBackend, preview, proc, render, row, settle, snapshot, started } from './helpers.ts';

const T1 = 't0000000000000001';
const refused = { code: 'failed', message: 'That did not work this time.' };
const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

describe('The window', () => {
  it('shows only its mark until it knows anything, then why it could not, with Try again', async () => {
    const backend = fakeBackend(snapshot());
    const app = new AppState(backend);
    const { target } = render(App, { app });
    expect(target.querySelector('.boot')?.getAttribute('aria-busy')).toBe('true');
    expect(target.querySelector('nav')).toBeNull();
    backend.snapshot.mockRejectedValueOnce(refused);
    await app.start();
    await settle();
    expect(target.querySelector('.boot-error')?.textContent).toContain(refused.message);
    await press(buttonByText(target, 'Try again'));
    expect(target.querySelector('nav')).not.toBeNull();
  });

  it('counts the programs that run beside Settings, and leads to what waits', async () => {
    const { app } = await started(snapshot({ processes: [proc()], approvals: [approval(T1, [preview()])] }));
    app.screen = 'history';
    const { target } = render(App, { app });
    await settle();
    expect(byTestId(target, 'menu-running').textContent).toBe('1');
    expect(byTestId(target, 'menu-running').getAttribute('aria-label')).toBe('1 program running');
    await press(buttonByText(byTestId(target, 'approval-band'), 'Review'));
    expect(app.screen).toBe('approvals');
    // Scrolling the page is followed.
    target.querySelector('main')?.dispatchEvent(new Event('scroll'));
    await settle();
    expect(absent(target, 'approval-band')).toBe(true);
  });

  it('opens no page with Ctrl and a number that has none, or without Ctrl alone', async () => {
    const { app } = await started();
    render(App, { app });
    const key = (init: KeyboardEventInit): boolean => {
      const e = new KeyboardEvent('keydown', { cancelable: true, bubbles: true, ...init });
      window.dispatchEvent(e);
      return e.defaultPrevented;
    };
    expect(key({ key: '0', ctrlKey: true })).toBe(false);
    expect(key({ key: 'a', ctrlKey: true })).toBe(false);
    for (const init of [{ key: '3' }, { key: '3', ctrlKey: true, altKey: true }, { key: '3', ctrlKey: true, shiftKey: true }, { key: '3', ctrlKey: true, metaKey: true }]) {
      expect(key(init)).toBe(false);
    }
    expect(app.screen).toBe('status');
    expect(key({ key: '3', ctrlKey: true })).toBe(true);
    expect(app.screen).toBe('folders');
  });

  it('asks before quitting while processes run', async () => {
    const { app } = await started(snapshot({ processes: [proc()] }));
    const { target } = render(App, { app });
    app.quitAsked = true;
    await settle();
    expect(byTestId(target, 'quit-notice').getAttribute('role')).toBe('alertdialog');
  });
});

describe('The Look page', () => {
  const choose = async (select: HTMLSelectElement, value: string): Promise<void> => {
    select.value = value;
    select.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
  };

  it('saves the language and loads the window again, the system one as none', async () => {
    const reload = vi.fn();
    vi.stubGlobal('location', { reload });
    try {
      const { app, backend } = await started();
      const { target } = render(LookScreen, { app });
      const select = byTestId<HTMLSelectElement>(target, 'language');
      await choose(select, 'de');
      expect(backend.setLanguage).toHaveBeenLastCalledWith('de');
      await choose(select, '');
      expect(backend.setLanguage).toHaveBeenLastCalledWith(null);
      expect(reload).toHaveBeenCalledTimes(2);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('keeps the language in force when it could not be saved, and says why', async () => {
    const { app, backend } = await started();
    const { target } = render(LookScreen, { app });
    const select = byTestId<HTMLSelectElement>(target, 'language');
    backend.setLanguage.mockRejectedValueOnce(refused);
    await choose(select, 'de');
    expect(select.value).toBe(app.language ?? '');
    expect(select.value).not.toBe('de');
    expect(byTestId(target, 'look-error').textContent).toContain(refused.message);
    await press(buttonByText(byTestId(target, 'look-error'), 'Dismiss'));
    expect(absent(target, 'look-error')).toBe(true);
    // A language in force is what is shown again.
    app.language = 'fr';
    flushSync();
    backend.setLanguage.mockRejectedValueOnce(refused);
    await choose(select, 'de');
    expect(select.value).toBe('fr');
  });

  it('reports no failure for a choice that is already being saved', async () => {
    const { app, backend } = await started();
    const { target } = render(LookScreen, { app });
    app.busy.add('language');
    app.busy.add('look');
    await choose(byTestId<HTMLSelectElement>(target, 'language'), 'de');
    await press(byTestId(target, 'look-text-larger'));
    expect(backend.setLanguage).not.toHaveBeenCalled();
    expect(backend.setLook).not.toHaveBeenCalled();
    expect(absent(target, 'look-error')).toBe(true);
  });
});

describe('The question before quitting', () => {
  const asked = async (processes = [proc()]) => {
    const s = await started(snapshot({ processes }));
    s.app.quitAsked = true;
    const shown = render(QuitNotice, { app: s.app });
    await settle();
    return { ...s, ...shown };
  };

  it('cancels with the button or Escape, and gives the focus back to where it was', async () => {
    for (const how of ['button', 'escape'] as const) {
      const before = document.createElement('button');
      document.body.appendChild(before);
      before.focus();
      const { app, backend, target, destroy } = await asked();
      expect(document.activeElement).toBe(byTestId(target, 'quit-cancel'));
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
      expect(app.quitAsked).toBe(true);
      if (how === 'button') await press(byTestId(target, 'quit-cancel'));
      else {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
        await settle();
      }
      expect(app.quitAsked).toBe(false);
      expect(backend.quitApp).not.toHaveBeenCalled();
      expect(document.activeElement).toBe(before);
      destroy();
      document.body.replaceChildren();
    }
  });

  it('cannot be cancelled once quitting is under way', async () => {
    const { app } = await asked();
    app.busy.add('quit');
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(app.quitAsked).toBe(true);
  });

  it('says why it could not quit', async () => {
    const { backend, target } = await asked();
    backend.quitApp.mockRejectedValueOnce(refused);
    await press(byTestId(target, 'quit-yes'));
    expect(byTestId(target, 'quit-error').textContent).toContain(refused.message);
  });

  it('says how many stop when only some are left running', async () => {
    const { target } = await asked([proc({ detached: true }), proc({ id: 'p2', task: 't2' })]);
    const text = byTestId(target, 'quit-running').textContent.replace(/\s+/g, ' ');
    expect(text).toContain('2 processes started by the AI are still running.');
    expect(text).toContain('Quitting Galamay stops 1 of them.');
    expect(text).toContain('1 background process is left running');
  });
});

describe('A task opened in History', () => {
  async function opened(r: Partial<HistoryRow> = {}, over: Partial<Snapshot> = {}, journal = [entry({ step: 1 }), entry({ step: 2 })]) {
    const s = await started(snapshot(over));
    s.backend.journal.mockResolvedValue(journal);
    const shown = render(TaskDetail, { app: s.app, row: row({ task: T1, ...r }) });
    await settle();
    return { ...s, ...shown };
  }
  const undoAll = async (t: ParentNode): Promise<void> => {
    await press(byTestId(t, 'undo-task'));
    await press(byTestId(t, 'undo-task-confirm-yes'));
  };

  it('says why an undo failed, and nothing when one already runs', async () => {
    const { app, backend, target } = await opened();
    backend.undo.mockRejectedValueOnce(refused);
    await undoAll(target);
    expect(byTestId(target, 'undo-error').textContent).toContain(refused.message);
    await press(buttonByText(byTestId(target, 'undo-error'), 'Dismiss'));
    expect(absent(target, 'undo-error')).toBe(true);

    await press(byTestId(target, 'undo-task'));
    const yes = byTestId<HTMLButtonElement>(target, 'undo-task-confirm-yes');
    app.busy.add(`undo:${T1}`);
    backend.undo.mockClear();
    yes.click();
    await settle();
    expect(backend.undo).not.toHaveBeenCalled();
    expect(absent(target, 'undo-error')).toBe(true);
    expect(target.textContent).toContain('Undoing');
  });

  it('keeps the changes when asked to, and gives the focus back', async () => {
    const { backend, target } = await opened({ live: true, state: 'running' });
    await press(byTestId(target, 'undo-task'));
    expect(byTestId(target, 'undo-task-confirm').textContent).toContain('The task is stopped first.');
    await press(buttonByText(byTestId(target, 'undo-task-confirm'), 'Keep the changes'));
    expect(backend.undo).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(byTestId(target, 'undo-task'));
  });

  it('speaks of one change as one', async () => {
    const { target } = await opened({}, {}, [entry({ step: 1 })]);
    expect(byTestId(target, 'undo-task').textContent).toContain('Undo the change');
    await press(byTestId(target, 'undo-task'));
    expect(byTestId(target, 'undo-task-confirm').textContent).toContain('Undo the change this task made?');
  });

  it('stops a task that runs, and says when it could not', async () => {
    const { backend, target } = await opened({ live: true, state: 'running' });
    backend.stopTask.mockRejectedValueOnce(refused);
    await press(buttonByText(target, 'Stop this task'));
    expect(byTestId(target, 'undo-error').textContent).toContain(refused.message);
    await press(buttonByText(target, 'Stop this task'));
    expect(backend.stopTask).toHaveBeenLastCalledWith(T1);
    expect(absent(target, 'undo-error')).toBe(true);
  });

  it('says that a task was tainted, and where one from a program came from', async () => {
    const chat = chatLabel({ chat: 'program:1', site: 'program', site_name: 'Another program' });
    const { target } = await opened({ tainted: true, chat, goal: '' });
    expect(target.querySelector('.tainted')?.textContent).toContain('Tainted.');
    expect(byTestId(target, 'task-from-program').textContent).not.toBe('');
    expect(byTestId(target, 'task-chat').textContent).not.toContain('From the chat');
    expect(target.querySelector('.goal')).toBeNull();
  });

  it('takes the chat from its steps when the record has none', async () => {
    const chat = chatLabel({ title: 'Older chat' });
    const { target } = await opened({ chat: null }, {}, [entry({ step: 1, chat })]);
    expect(byTestId(target, 'task-chat').textContent).toContain('Older chat');
  });

  it('shows what the chat was given and why the steps could not be read', async () => {
    const chat = chatLabel({ chat: 'c1' });
    const s = await started(
      snapshot({ instruction_uses: [{ chat, files: [{ path: '/work/GALAMAY.md', user_wide: false, chars: 10, cut: false, masked: 0 }], skipped: [], skills: 0 }] }),
    );
    s.backend.journal.mockRejectedValue(refused);
    const { target } = render(TaskDetail, { app: s.app, row: row({ task: T1, chat, done: 1 }) });
    await settle();
    expect(target.textContent).toContain('GALAMAY.md');
    expect(target.textContent).toContain(refused.message);
    expect(allByTestId(target, 'undo-task')).toHaveLength(1);
  });
});
