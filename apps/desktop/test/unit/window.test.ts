// The window itself: its menu, its own title bar, the Look page, and the arm
// that holds up what waits. Where the arm moves is not measured here (jsdom
// draws nothing); what it says, and when it must not be there, is.
import { flushSync } from 'svelte';
import { describe, expect, it } from 'vitest';
import App from '../../src/App.svelte';
import LookScreen from '../../src/screens/LookScreen.svelte';
import { SETTINGS_PLACES, placeOf } from '../../src/lib/places.ts';
import { blot } from '../../src/lib/ink.ts';
import { HOSTILE, approval, byTestId, click, injected, preview, render, row, scope, settle, snapshot, started } from './helpers.ts';

const root = document.documentElement;

describe('The menu', () => {
  it('lists its places, and every row of Settings is one click behind it', async () => {
    const { app } = await started();
    const { target } = render(App, { app });
    const menu = [...target.querySelectorAll('nav [data-place]')].map((b) => b.textContent.trim());
    expect(menu).toEqual(['Home', 'Running', 'History', 'Folders', 'Tools', 'Approvals', 'Settings']);
    for (const p of SETTINGS_PLACES) {
      click(byTestId(target, 'tab-settings'));
      await settle();
      click(byTestId(target, `tab-${p.id}`));
      await settle();
      expect(app.screen).toBe(p.id);
      expect(placeOf(app.screen)).toBe('settings');
      // The menu still shows where this is, and the way back is on the page.
      expect(byTestId(target, 'tab-settings').getAttribute('aria-current')).toBe('page');
      click(byTestId(target, 'back'));
      await settle();
      expect(app.screen).toBe('settings');
    }
  });

  it('gives each page of Settings the title its row has', async () => {
    const { app } = await started();
    const { target } = render(App, { app });
    // Running is a page of its own in the menu, under its own name.
    for (const p of SETTINGS_PLACES.filter((x) => x.id !== 'about' && x.id !== 'processes')) {
      app.screen = p.id;
      await settle();
      expect(target.querySelector('main h1')?.textContent).toBe(p.label);
    }
  });
});

describe('The title bar', () => {
  it('asks Windows for each button, and to move the window from its empty part only', async () => {
    const { app, backend } = await started();
    const { target } = render(App, { app });
    for (const [id, action] of [
      ['win-min', 'minimize'],
      ['win-max', 'maximize'],
      ['win-close', 'close'],
    ] as const) {
      click(byTestId(target, id));
      await settle();
      expect(backend.windowControl).toHaveBeenLastCalledWith(action);
    }
    backend.windowControl.mockClear();
    byTestId(target, 'win-close').dispatchEvent(new MouseEvent('pointerdown', { button: 0, bubbles: true }));
    expect(backend.windowControl).not.toHaveBeenCalled();
    byTestId(target, 'titlebar').dispatchEvent(new MouseEvent('pointerdown', { button: 2, bubbles: true }));
    expect(backend.windowControl).not.toHaveBeenCalled();
    byTestId(target, 'titlebar').dispatchEvent(new MouseEvent('pointerdown', { button: 0, bubbles: true }));
    expect(backend.windowControl).toHaveBeenLastCalledWith('drag');
  });

  it('is there when the engine could not start, so the window can still be closed', async () => {
    const { app } = await started(snapshot({ engine: { state: 'failed', kind: 'in_use', message: 'In use.', detail: '' }, status: null }));
    const { target } = render(App, { app });
    byTestId(target, 'win-close');
    byTestId(target, 'failure-title');
  });
});

describe('The look', () => {
  it('applies a choice at once and saves it whole', async () => {
    const { app, backend } = await started();
    const { target } = render(LookScreen, { app });
    expect(root.dataset['motion']).toBe('lively');
    expect(root.dataset['theme']).toBeUndefined();
    click(byTestId(target, 'look-style-simple'));
    await settle();
    expect(root.dataset['motion']).toBe('simple');
    click(byTestId(target, 'look-theme-dark'));
    await settle();
    expect(root.dataset['theme']).toBe('dark');
    expect(backend.setLook).toHaveBeenLastCalledWith({ style: 'simple', text: 'medium', theme: 'dark', spacing: 'roomy' });
    click(byTestId(target, 'look-theme-system'));
    await settle();
    expect(root.dataset['theme']).toBeUndefined();
  });

  it('goes back when the choice could not be saved, and says so', async () => {
    const { app, backend } = await started();
    const { target } = render(LookScreen, { app });
    backend.setLook.mockRejectedValueOnce({ code: 'failed', message: 'Galamay could not save this setting.' });
    click(byTestId(target, 'look-text-larger'));
    await settle();
    expect(root.dataset['text']).toBe('medium');
    expect(byTestId<HTMLInputElement>(target, 'look-text-medium').checked).toBe(true);
    expect(byTestId(target, 'look-error').textContent).toContain('could not save');
  });

  it('starts with the saved look', async () => {
    await started(snapshot({ look: { style: 'still', text: 'large', theme: 'light', spacing: 'compact' } }));
    expect(['motion', 'text', 'theme', 'spacing'].map((k) => root.dataset[k])).toEqual(['still', 'large', 'light', 'compact']);
  });

  it('spreads the ink from where it was clicked', () => {
    const points = blot(10, 20, 0, 0.4, [1, 2, 3]).match(/10\.0px 20\.0px/g);
    expect(points).toHaveLength(90);
  });
});

describe('The arm', () => {
  const ask = (over = {}): ReturnType<typeof snapshot> => snapshot({ scopes: [scope()], approvals: [approval('t1', [preview(over)])], history: [row({ task: 't1', live: true, state: 'waiting_approval' })] });

  it('shows the words of the question as plain text, and the tag opens Approvals', async () => {
    const { app, backend } = await started(ask({ summary: HOSTILE.script }));
    const { target } = render(App, { app });
    await settle();
    const tag = target.querySelector('[data-testid="stage"] .tag') as HTMLElement;
    expect(injected(tag)).toEqual([]);
    expect(tag.textContent.trim()).not.toBe('');
    // It is decoration over the same words on the page: out of the Tab order and unread.
    expect(tag.tabIndex).toBe(-1);
    expect(byTestId(target, 'stage').getAttribute('aria-hidden')).toBe('true');
    click(tag);
    await settle();
    expect(app.screen).toBe('approvals');
    expect(backend.decide).not.toHaveBeenCalled();
  });

  it('is not drawn at all in the simple look', async () => {
    const { app } = await started({ ...ask(), look: { style: 'simple', text: 'medium', theme: 'system', spacing: 'roomy' } });
    const { target } = render(App, { app });
    await settle();
    expect(target.querySelector('[data-testid="stage"]')).toBeNull();
    expect(byTestId(target, 'status-headline').textContent).toBe('One question for you');
    void app.setLook({ style: 'still' });
    flushSync();
    byTestId(target, 'stage');
  });

  it('holds nothing over an open question, even when one comes while it carries an answer', async () => {
    const snap = ask();
    const { app } = await started(snap);
    const { target } = render(App, { app });
    await settle();
    click(byTestId(target, 'read-it'));
    await settle();
    const tag = target.querySelector('[data-testid="stage"] .tag') as HTMLElement;
    const first = snap.approvals[0];
    if (!first) throw new Error('no approval');
    snap.approvals = [approval('t1', [preview({ call_id: 'next' })])];
    await app.decide('t1', first.calls, true, 'once');
    await settle();
    expect(byTestId(target, 'approval-call').dataset['call']).toBe('next');
    expect(tag.hidden).toBe(true);
  });
});
