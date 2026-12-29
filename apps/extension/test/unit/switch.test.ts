// @vitest-environment jsdom
/**
 * How Galamay works in this browser (every chat, only when the user asks, or
 * off): the setting as stored, the chats chosen, the messages that carry
 * them, the chip word, the refusal the app gets, and the top of the side
 * panel. What a page does is in engage.test.ts and in adapter.test.ts
 * ("switched off").
 */
import { describe, expect, it } from 'vitest';
import { render } from './render-body.ts';
import {
  applyTaskState,
  chipWord,
  durablePart,
  emptyState,
  notTyped,
  reviveDurable,
  reviveSettings,
  reviveState,
  sessionPart,
  setChosen,
  type TabRecord,
} from '../../src/background/state.ts';
import {
  MAX_CHOSEN,
  NOT_IN_USE,
  SWITCHED_OFF,
  activeOn,
  defaultSettings,
  modeOn,
  parseBgToContent,
  parseContentMessage,
  parsePanelMessage,
  type Mode,
  type Settings,
  type TaskView,
} from '../../src/shared/internal.ts';
import { CHIP_LOOK } from '../../src/content/chip.ts';
import Switches from '../../src/ui/components/Switches.svelte';
import UseHere from '../../src/ui/components/UseHere.svelte';

const tab = (n: number, provider: string, inUse = false): TabRecord => ({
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
  inUse,
});

const settings = (mode: Mode, offSites: string[] = [], collapse = true): Settings => ({ mode, offSites, collapse, skipCard: true, pacing: {} });

describe('the setting', () => {
  it('is "Every chat" by default, for a new install', () => {
    expect(defaultSettings()).toEqual({ mode: 'every', offSites: [], collapse: true, skipCard: true, pacing: {} });
    expect(emptyState().settings).toEqual(defaultSettings());
    expect(activeOn(defaultSettings(), 'mock', false)).toBe(true);
  });

  it('every chat, only chosen chats, or none; a site switched off wins over everything', () => {
    expect(activeOn(settings('every'), 'mock', false)).toBe(true);
    expect(activeOn(settings('off'), 'mock', true)).toBe(false);
    expect(activeOn(settings('every', ['grok']), 'grok', true)).toBe(false);
    expect(activeOn(settings('ask', ['grok']), 'grok', true)).toBe(false);
    expect(activeOn(settings('every', ['grok']), 'mock', false)).toBe(true);
    expect(modeOn(settings('every', ['grok']), 'grok')).toBe('off');
    expect(modeOn(settings('ask', ['grok']), 'mock')).toBe('ask');
  });

  it('is kept in the durable part, so it outlives a browser restart, and not in the session part', () => {
    const s = emptyState();
    s.settings = settings('every', ['grok'], false);
    const stored = JSON.parse(JSON.stringify(durablePart(s))) as unknown;
    expect(Object.keys(sessionPart(s))).not.toContain('settings');
    const back = emptyState();
    expect(reviveDurable(back, stored)).toBe(true);
    expect(back.settings).toEqual(settings('every', ['grok'], false));
  });

  it('what the on/off switch stored keeps its meaning: on is every chat, off is off; nothing stored is the default', () => {
    const back = emptyState();
    expect(reviveDurable(back, { v: 1, sendLog: {}, chatAliases: {}, turns: {}, settings: { on: true, offSites: [], collapse: true } })).toBe(true);
    expect(back.settings.mode).toBe('every');
    expect(reviveSettings({ on: false, offSites: ['grok'], collapse: false })).toEqual(settings('off', ['grok'], false));
    expect(reviveDurable(back, { v: 1, sendLog: {}, chatAliases: {}, turns: {} })).toBe(true);
    expect(back.settings).toEqual(defaultSettings());
    // A mode, once stored, wins over an old switch value.
    expect(reviveSettings({ mode: 'off', on: true }).mode).toBe('off');
  });

  it('keeps only well-formed parts of what was stored', () => {
    expect(reviveSettings({ mode: 'sometimes', on: 'no', offSites: 'grok' })).toEqual(defaultSettings());
    expect(reviveSettings({ mode: 'every', offSites: ['grok', 'grok', '', 5, 'x'.repeat(65)], collapse: true })).toEqual(settings('every', ['grok']));
    // The shortest time between Galamay's messages, per site: kept to 0 to 60 s, anything else left out.
    expect(reviveSettings({ mode: 'ask', pacing: { grok: 5000, chatgpt: 90_000, gemini: -3, claude: 'x', '': 1000 } }).pacing).toEqual({ grok: 5000, chatgpt: 60_000, gemini: 0 });
    expect(reviveSettings(null)).toEqual(defaultSettings());
    expect(reviveSettings({ collapse: 'no' }).collapse).toBe(true);
    // Skipping a site's "which reply is better" question: on unless the user turned it off.
    expect(defaultSettings().skipCard).toBe(true);
    expect(reviveSettings({ skipCard: false }).skipCard).toBe(false);
    expect(reviveSettings({ skipCard: 'no' }).skipCard).toBe(true);
  });
});

describe('the chats chosen ("Only when I ask")', () => {
  it('are kept per site for the browser session only, in the session part', () => {
    const s = emptyState();
    expect(setChosen(s, 'grok', 'c1', true)).toBe(true);
    expect(setChosen(s, 'grok', 'c1', true)).toBe(false);
    expect(setChosen(s, 'chatgpt', 'c2', true)).toBe(true);
    expect(s.chosen).toEqual({ grok: ['c1'], chatgpt: ['c2'] });
    expect(Object.keys(durablePart(s))).not.toContain('chosen');
    const back = reviveState(JSON.parse(JSON.stringify(sessionPart(s))) as unknown);
    expect(back.chosen).toEqual({ grok: ['c1'], chatgpt: ['c2'] });
    expect(setChosen(back, 'grok', 'c1', false)).toBe(true);
    expect(back.chosen).toEqual({ chatgpt: ['c2'] });
  });

  it('are bounded: the oldest of the site with the most go first', () => {
    const s = emptyState();
    for (let i = 0; i < MAX_CHOSEN; i++) setChosen(s, 'grok', `g${i}`, true);
    setChosen(s, 'mock', 'm0', true);
    const all = Object.values(s.chosen).flat();
    expect(all).toHaveLength(MAX_CHOSEN);
    expect(s.chosen['grok']?.[0]).toBe('g1');
    expect(s.chosen['mock']).toEqual(['m0']);
  });

  it('a stored list keeps only well-formed ids', () => {
    const back = reviveState({ chosen: { grok: ['c1', 5, '', 'c1', 'x'.repeat(257)], '': ['c'], bad: 'c' } });
    expect(back.chosen).toEqual({ grok: ['c1'] });
  });
});

describe('messages', () => {
  it('the side panel sets the mode, a site switch, and the use of the chat in a tab', () => {
    for (const mode of ['every', 'ask', 'off'] as const) expect(parsePanelMessage({ k: 'mode', mode })).toEqual({ k: 'mode', mode });
    expect(parsePanelMessage({ k: 'mode', mode: 'on' })).toBeNull();
    expect(parsePanelMessage({ k: 'switch', on: true, provider: 'grok' })).toEqual({ k: 'switch', on: true, provider: 'grok' });
    expect(parsePanelMessage({ k: 'switch', on: false })).toBeNull();
    expect(parsePanelMessage({ k: 'switch', on: 'off', provider: 'grok' })).toBeNull();
    expect(parsePanelMessage({ k: 'switch', on: false, provider: '' })).toBeNull();
    expect(parsePanelMessage({ k: 'switch', on: false, provider: 'x'.repeat(65) })).toBeNull();
    expect(parsePanelMessage({ k: 'use', tab: 3, on: true })).toEqual({ k: 'use', tab: 3, on: true });
    expect(parsePanelMessage({ k: 'use', tab: -1, on: true })).toBeNull();
    expect(parsePanelMessage({ k: 'use', tab: 3 })).toBeNull();
  });

  it('collapsing is turned on or off from the side panel, and a page is told at once and when it says hello', () => {
    expect(parsePanelMessage({ k: 'collapse', on: false })).toEqual({ k: 'collapse', on: false });
    expect(parsePanelMessage({ k: 'collapse', on: 'yes' })).toBeNull();
    expect(parseBgToContent({ k: 'collapse', on: true })).toEqual({ k: 'collapse', on: true });
    const init = { k: 'init', instructions: null, delivered: {}, expect: null, reported: {}, turns: {} };
    expect(parseBgToContent({ ...init, collapse: false })).toMatchObject({ collapse: false });
    expect(parseBgToContent(init)).toMatchObject({ collapse: true });
  });

  it("skipping a site's question is turned on or off from the side panel, and a page is told at once and when it says hello", () => {
    expect(parsePanelMessage({ k: 'skip_card', on: false })).toEqual({ k: 'skip_card', on: false });
    expect(parsePanelMessage({ k: 'skip_card', on: 'yes' })).toBeNull();
    expect(parseBgToContent({ k: 'skip_card', on: true })).toEqual({ k: 'skip_card', on: true });
    expect(parseBgToContent({ k: 'skip_card', on: 1 })).toBeNull();
    const init = { k: 'init', instructions: null, delivered: {}, expect: null, reported: {}, turns: {} };
    expect(parseBgToContent({ ...init, skipCard: false })).toMatchObject({ skipCard: false });
    expect(parseBgToContent(init)).toMatchObject({ skipCard: true });
  });

  it('a page is told its mode and the chosen chats of its site; a mode not said is the default, which does nothing alone', () => {
    expect(parseBgToContent({ k: 'mode', mode: 'every' })).toEqual({ k: 'mode', mode: 'every' });
    expect(parseBgToContent({ k: 'mode', mode: true })).toBeNull();
    expect(parseBgToContent({ k: 'use', on: true })).toEqual({ k: 'use', on: true });
    expect(parseBgToContent({ k: 'chosen', ids: ['a', 5, ''] })).toEqual({ k: 'chosen', ids: ['a'] });
    const init = { k: 'init', instructions: null, delivered: {}, expect: null, reported: {}, turns: {} };
    expect(parseBgToContent({ ...init, mode: 'off', chosen: ['c1'] })).toMatchObject({ mode: 'off', chosen: ['c1'] });
    expect(parseBgToContent(init)).toMatchObject({ mode: 'ask', chosen: [] });
    expect(parseBgToContent({ ...init, mode: 'sometimes' })).toMatchObject({ mode: 'ask' });
  });

  it('a page says whether the chat it shows is in use', () => {
    expect(parseContentMessage({ k: 'in_use', on: true, chatId: 'c1', remember: true })).toEqual({ k: 'in_use', on: true, chatId: 'c1', remember: true });
    expect(parseContentMessage({ k: 'in_use', on: false, chatId: null, remember: false })).toEqual({ k: 'in_use', on: false, chatId: null, remember: false });
    expect(parseContentMessage({ k: 'in_use', on: false, chatId: '', remember: false })).toBeNull();
    expect(parseContentMessage({ k: 'in_use', on: 1, chatId: null, remember: false })).toBeNull();
  });
});

describe('the chip', () => {
  it('says off where Galamay is off and "not in use" in a chat it is not used in, with the quiet look of idle', () => {
    const s = emptyState();
    s.settings = settings('every');
    s.tabs['1'] = tab(1, 'mock');
    s.tabs['2'] = tab(2, 'grok');
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 1, task: 'a', state: 'running' }, 1, 'S1');
    expect(chipWord(s, 1, 'S1')).toBe('working');
    s.settings = settings('off');
    expect(chipWord(s, 1, 'S1')).toBe('off');
    s.settings = settings('every', ['grok']);
    expect(chipWord(s, 1, 'S1')).toBe('working');
    expect(chipWord(s, 2, 'S1')).toBe('off');
    s.settings = settings('ask');
    expect(chipWord(s, 1, 'S1')).toBe('not in use');
    expect(chipWord(s, 2, 'S1')).toBe('not in use');
    s.tabs['1'].inUse = true;
    expect(chipWord(s, 1, 'S1')).toBe('working');
    s.settings = settings('ask', ['mock']);
    expect(chipWord(s, 1, 'S1')).toBe('off');
    expect(CHIP_LOOK.off).toEqual(CHIP_LOOK.idle);
    expect(CHIP_LOOK['not in use']).toEqual(CHIP_LOOK.idle);
  });
});

describe('a text the app asks to type where Galamay is not used', () => {
  it('is refused in plain words as not typed, so it can be typed once Galamay is used there again', () => {
    expect(SWITCHED_OFF).toBe('Galamay is switched off in the browser');
    expect(NOT_IN_USE).toBe('Galamay is not in use in this chat');
    expect(notTyped(SWITCHED_OFF)).toBe(true);
    expect(notTyped(NOT_IN_USE)).toBe(true);
  });
});

describe('the top of the side panel', () => {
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
  const GROK = { id: 'grok', name: 'Grok' };
  const show = (s: Settings, site: { id: string; name: string } | null, chat: { inUse: boolean } | null = null): string =>
    render(Switches, {
      props: { settings: s, site, chat, onmode: () => undefined, onswitch: () => undefined, onuse: () => undefined, oncollapse: () => undefined, onagain: () => undefined },
    }).body;
  /** What stays in view in the panel itself. */
  const here = (s: Settings, site: { id: string; name: string } | null, chat: { inUse: boolean } | null = null, t: TaskView | null = null): string =>
    render(UseHere, { props: { settings: s, site, chat, task: t, onuse: () => undefined } }).body;

  it('three positions, the one in force checked and marked', () => {
    for (const mode of ['every', 'ask', 'off'] as const) {
      const html = show(settings(mode), GROK);
      expect(html).toContain('Every chat');
      expect(html).toContain('Only when I ask');
      expect(html).toMatch(new RegExp(`<input[^>]*type="radio"[^>]*checked[^>]*data-testid="mode-${mode}"`));
      for (const other of ['every', 'ask', 'off'].filter((m) => m !== mode)) {
        expect(html).not.toMatch(new RegExp(`<input[^>]*checked[^>]*data-testid="mode-${other}"`));
      }
    }
  });

  it('every chat: the site switch and collapsing, no button for the chat', () => {
    const html = show(settings('every'), GROK, { inUse: false });
    expect(html).toContain('On Grok');
    expect(html).toMatch(/<input[^>]*checked[^>]*data-testid="switch-site"/);
    expect(html).toMatch(/<input[^>]*checked[^>]*data-testid="switch-collapse"/);
    expect(html).not.toContain('data-testid="use-chat"');
    expect(html).not.toContain('data-testid="off-note"');
  });

  it('only when I ask: "Use Galamay in this chat" on a chat page, and "Stop using" once it is used', () => {
    const offered = here(settings('ask'), GROK, { inUse: false });
    expect(offered).toMatch(/<button[^>]*class="btn btn-ink"[^>]*data-testid="use-chat"[^>]*>Use Galamay in this chat<\/button>/);
    expect(show(settings('ask'), GROK, { inUse: false })).toContain('data-testid="ask-note"');
    expect(here(settings('ask'), GROK, { inUse: true })).not.toContain('data-testid="use-chat"');
    const used = show(settings('ask'), GROK, { inUse: true });
    expect(used).toContain('Galamay is used in this chat.');
    expect(used).toMatch(/<button[^>]*data-testid="stop-chat"[^>]*>Stop using Galamay in this chat<\/button>/);
    expect(used).not.toContain('data-testid="use-chat"');
  });

  it('no chat button where the tab is not a chat page Galamay can work in, or the site is off', () => {
    expect(here(settings('ask'), GROK, null)).not.toContain('data-testid="use-chat"');
    expect(here(settings('ask'), null, null)).not.toContain('data-testid="use-chat"');
    expect(here(settings('ask', ['grok']), GROK, { inUse: false })).not.toContain('data-testid="use-chat"');
    expect(here(settings('off'), GROK, { inUse: false })).not.toContain('data-testid="use-chat"');
  });

  it('off: says what off means, and offers no site switch and no collapsing', () => {
    const html = show(settings('off'), GROK, { inUse: false });
    expect(html).toContain('nothing is added to your messages, nothing is typed and nothing is read');
    expect(html).not.toContain('data-testid="switch-site"');
    expect(html).not.toContain('data-testid="switch-collapse"');
  });

  it('off on the site shown: the site switch is not checked and says so', () => {
    const html = show(settings('every', ['grok']), GROK);
    expect(html).not.toMatch(/<input[^>]*checked[^>]*data-testid="switch-site"/);
    expect(html).toContain('Galamay leaves Grok alone');
  });

  it("collapsing names the AI's requests too, and is unchecked when set off", () => {
    expect(show(settings('ask'), null)).toContain("Collapse Galamay's text in the chat (instructions, results and the AI's requests");
    expect(show(settings('ask', [], false), null)).not.toMatch(/<input[^>]*checked[^>]*data-testid="switch-collapse"/);
  });

  it("the switch for a site's 'which reply is better' question is checked by default, says what it does, and is unchecked when set off", () => {
    const shown = (s: Settings): string =>
      render(Switches, {
        props: { settings: s, site: GROK, chat: null, onmode: () => undefined, onswitch: () => undefined, onuse: () => undefined, oncollapse: () => undefined, onskipcard: () => undefined, onagain: () => undefined },
      }).body;
    const on = shown(settings('every'));
    expect(on).toMatch(/<input[^>]*checked[^>]*data-testid="switch-skip-card"/);
    expect(on).toContain("Skip a site's 'which reply is better' question");
    expect(on).toContain('ChatGPT sometimes writes two replies and asks which is better. Galamay presses Skip so the task goes on.');
    expect(shown({ ...settings('every'), skipCard: false })).not.toMatch(/<input[^>]*checked[^>]*data-testid="switch-skip-card"/);
    expect(show(settings('every'), GROK)).not.toContain('data-testid="switch-skip-card"');
  });

  it('a task of the tab shown that still goes on is told plainly how to let it go on', () => {
    for (const state of ['running', 'waiting_approval', 'paused'] as const) {
      expect(here(settings('off'), GROK, { inUse: false }, task(state))).toContain('Galamay is switched off in the browser. Switch it on to let the task go on.');
      expect(here(settings('every', ['grok']), GROK, { inUse: false }, task(state))).toContain('data-testid="switched-off-task"');
      expect(here(settings('ask'), GROK, { inUse: false }, task(state))).toContain(
        'Galamay is not in use in this chat. Choose Use Galamay in this chat to let the task go on.',
      );
      expect(here(settings('ask'), GROK, { inUse: true }, task(state))).not.toContain('data-testid="switched-off-task"');
      expect(here(settings('every'), GROK, { inUse: false }, task(state))).not.toContain('data-testid="switched-off-task"');
    }
    for (const t of [task('done'), task('stopped'), task('running', true)]) {
      expect(here(settings('off'), GROK, null, t)).not.toContain('data-testid="switched-off-task"');
    }
  });
});
