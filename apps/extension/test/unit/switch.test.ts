/**
 * Galamay on or off: the setting as stored, the messages that carry it, the
 * chip word, the refusal the app gets, and the switches in the side panel.
 * What the page does when switched off is in adapter.test.ts ("switched off").
 */
import { describe, expect, it } from 'vitest';
import { render } from 'svelte/server';
import {
  applyTaskState,
  chipWord,
  durablePart,
  emptyState,
  notTyped,
  reviveDurable,
  reviveSettings,
  sessionPart,
  type TabRecord,
} from '../../src/background/state.ts';
import {
  SWITCHED_OFF,
  activeOn,
  defaultSettings,
  parseBgToContent,
  parsePanelMessage,
  type TaskView,
} from '../../src/shared/internal.ts';
import { CHIP_LOOK } from '../../src/content/chip.ts';
import Switches from '../../src/ui/components/Switches.svelte';

const tab = (n: number, provider: string): TabRecord => ({
  tab: n,
  provider,
  state: 'ready',
  chatId: null,
  session: 'S'.repeat(22),
  chat: 'S'.repeat(22),
  live: true,
  instructions: null,
  delivered: {},
  expect: null,
  reported: {},
});

describe('the setting', () => {
  it('is on by default, everywhere', () => {
    expect(defaultSettings()).toEqual({ on: true, offSites: [], collapse: true });
    expect(emptyState().settings).toEqual({ on: true, offSites: [], collapse: true });
    expect(activeOn(defaultSettings(), 'mock')).toBe(true);
  });

  it('off everywhere wins over every site; off on one site leaves the others on', () => {
    expect(activeOn({ on: false, offSites: [], collapse: true }, 'mock')).toBe(false);
    expect(activeOn({ on: true, offSites: ['grok'], collapse: true }, 'grok')).toBe(false);
    expect(activeOn({ on: true, offSites: ['grok'], collapse: true }, 'mock')).toBe(true);
  });

  it('is kept in the durable part, so it outlives a browser restart, and not in the session part', () => {
    const s = emptyState();
    s.settings = { on: false, offSites: ['grok'], collapse: true };
    const stored = JSON.parse(JSON.stringify(durablePart(s))) as unknown;
    expect(Object.keys(sessionPart(s))).not.toContain('settings');
    // A browser restart: the session state is gone, the durable part is read back.
    const back = emptyState();
    expect(reviveDurable(back, stored)).toBe(true);
    expect(back.settings).toEqual({ on: false, offSites: ['grok'], collapse: true });
  });

  it('what an older version stored (no settings) means on', () => {
    const back = emptyState();
    back.settings.on = false;
    expect(reviveDurable(back, { v: 1, sendLog: {}, chatAliases: {}, turns: {} })).toBe(true);
    expect(back.settings).toEqual({ on: true, offSites: [], collapse: true });
  });

  it('keeps only well-formed parts of what was stored', () => {
    expect(reviveSettings({ on: 'no', offSites: 'grok' })).toEqual({ on: true, offSites: [], collapse: true });
    expect(reviveSettings({ on: false, offSites: ['grok', 'grok', '', 5, 'x'.repeat(65)], collapse: true })).toEqual({ on: false, offSites: ['grok'], collapse: true });
    expect(reviveSettings(null)).toEqual({ on: true, offSites: [], collapse: true });
  });

  it("collapsing Galamay's text is on by default and kept like the switch", () => {
    const s = emptyState();
    s.settings.collapse = false;
    const back = emptyState();
    expect(reviveDurable(back, JSON.parse(JSON.stringify(durablePart(s))) as unknown)).toBe(true);
    expect(back.settings.collapse).toBe(false);
    expect(reviveSettings({ collapse: 'no' }).collapse).toBe(true);
  });
});

describe('messages', () => {
  it('the side panel switches everywhere or on one site', () => {
    expect(parsePanelMessage({ k: 'switch', on: false })).toEqual({ k: 'switch', on: false });
    expect(parsePanelMessage({ k: 'switch', on: true, provider: 'grok' })).toEqual({ k: 'switch', on: true, provider: 'grok' });
    expect(parsePanelMessage({ k: 'switch', on: 'off' })).toBeNull();
    expect(parsePanelMessage({ k: 'switch', on: false, provider: '' })).toBeNull();
    expect(parsePanelMessage({ k: 'switch', on: false, provider: 5 })).toBeNull();
    expect(parsePanelMessage({ k: 'switch', on: false, provider: 'x'.repeat(65) })).toBeNull();
  });

  it('collapsing is turned on or off from the side panel, and a page is told at once and when it says hello', () => {
    expect(parsePanelMessage({ k: 'collapse', on: false })).toEqual({ k: 'collapse', on: false });
    expect(parsePanelMessage({ k: 'collapse', on: 'yes' })).toBeNull();
    expect(parseBgToContent({ k: 'collapse', on: true })).toEqual({ k: 'collapse', on: true });
    expect(parseBgToContent({ k: 'collapse' })).toBeNull();
    const init = { k: 'init', instructions: null, delivered: {}, expect: null, reported: {}, turns: {} };
    expect(parseBgToContent({ ...init, collapse: false })).toMatchObject({ collapse: false });
    expect(parseBgToContent(init)).toMatchObject({ collapse: true });
  });

  it('a page is told at once, and when it says hello', () => {
    expect(parseBgToContent({ k: 'active', on: false })).toEqual({ k: 'active', on: false });
    expect(parseBgToContent({ k: 'active', on: 0 })).toBeNull();
    const init = { k: 'init', instructions: null, delivered: {}, expect: null, reported: {}, turns: {} };
    expect(parseBgToContent({ ...init, active: false })).toMatchObject({ k: 'init', active: false });
    // Switching off is always said; a message without it means on.
    expect(parseBgToContent(init)).toMatchObject({ k: 'init', active: true });
  });
});

describe('the chip', () => {
  it('says off on a page where Galamay is off, whatever the task does, and has the quiet look of idle', () => {
    const s = emptyState();
    s.tabs['1'] = tab(1, 'mock');
    s.tabs['2'] = tab(2, 'grok');
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 1, task: 'a', state: 'running' }, 1, 'S1');
    expect(chipWord(s, 1, 'S1')).toBe('working');
    s.settings.on = false;
    expect(chipWord(s, 1, 'S1')).toBe('off');
    expect(chipWord(s, 2, 'S1')).toBe('off');
    s.settings = { on: true, offSites: ['grok'], collapse: true };
    expect(chipWord(s, 1, 'S1')).toBe('working');
    expect(chipWord(s, 2, 'S1')).toBe('off');
    expect(CHIP_LOOK.off).toEqual(CHIP_LOOK.idle);
  });
});

describe('a text the app asks to type while Galamay is off', () => {
  it('is refused in plain words as not typed, so it can be typed once Galamay is on again', () => {
    expect(SWITCHED_OFF).toBe('Galamay is switched off in the browser');
    expect(notTyped(SWITCHED_OFF)).toBe(true);
  });
});

describe('the switches in the side panel', () => {
  const task = (state: TaskView['state'], gone = false): TaskView => ({
    task: 't',
    tab: 1,
    state,
    reason: null,
    cards: [],
    approval: null,
    undo: null,
    error: null,
    updatedAt: 1,
    ...(gone ? { gone: true } : {}),
  });
  const show = (settings: { on: boolean; offSites: string[]; collapse: boolean }, site: { id: string; name: string } | null, t: TaskView | null = null): string =>
    render(Switches, { props: { settings, site, task: t, onswitch: () => undefined, oncollapse: () => undefined } }).body;

  it('on: one switch, checked, and one for the site of the tab shown', () => {
    const html = show({ on: true, offSites: [], collapse: true }, { id: 'grok', name: 'Grok' });
    expect(html).toContain('Galamay is on');
    expect(html).toMatch(/<input[^>]*type="checkbox"[^>]*role="switch"[^>]*checked[^>]*data-testid="switch-on"/);
    expect(html).toContain('On Grok');
    expect(html).toMatch(/<input[^>]*checked[^>]*data-testid="switch-site"/);
    expect(html).not.toContain('data-testid="off-note"');
  });

  it('offers collapsing next to the switch while Galamay is on, checked by default', () => {
    expect(show({ on: true, offSites: [], collapse: true }, null)).toMatch(/<input[^>]*checked[^>]*data-testid="switch-collapse"/);
    expect(show({ on: true, offSites: [], collapse: false }, null)).not.toMatch(/<input[^>]*checked[^>]*data-testid="switch-collapse"/);
    expect(show({ on: true, offSites: [], collapse: true }, null)).toContain("Collapse Galamay's text in the chat");
    expect(show({ on: false, offSites: [], collapse: true }, null)).not.toContain('data-testid="switch-collapse"');
  });

  it('off: says what off means, and offers no site switch', () => {
    const html = show({ on: false, offSites: [], collapse: true }, { id: 'grok', name: 'Grok' });
    expect(html).toContain('Galamay is off');
    expect(html).not.toMatch(/<input[^>]*checked[^>]*data-testid="switch-on"/);
    expect(html).toContain('nothing is added to your messages, nothing is typed and nothing is read');
    expect(html).not.toContain('data-testid="switch-site"');
  });

  it('off on the site shown: the site switch is not checked and says so', () => {
    const html = show({ on: true, offSites: ['grok'], collapse: true }, { id: 'grok', name: 'Grok' });
    expect(html).not.toMatch(/<input[^>]*checked[^>]*data-testid="switch-site"/);
    expect(html).toContain('Galamay leaves Grok alone');
  });

  it('a task of the tab shown that still goes on is told plainly how to let it go on', () => {
    for (const state of ['running', 'waiting_approval', 'paused'] as const) {
      expect(show({ on: false, offSites: [], collapse: true }, { id: 'grok', name: 'Grok' }, task(state))).toContain(
        'Galamay is switched off in the browser. Switch it on to let the task go on.',
      );
      expect(show({ on: true, offSites: ['grok'], collapse: true }, { id: 'grok', name: 'Grok' }, task(state))).toContain('data-testid="switched-off-task"');
      expect(show({ on: true, offSites: [], collapse: true }, { id: 'grok', name: 'Grok' }, task(state))).not.toContain('data-testid="switched-off-task"');
    }
    for (const t of [task('done'), task('stopped'), task('running', true)]) {
      expect(show({ on: false, offSites: [], collapse: true }, { id: 'grok', name: 'Grok' }, t)).not.toContain('data-testid="switched-off-task"');
    }
  });
});
