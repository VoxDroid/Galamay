// @vitest-environment jsdom
/**
 * The side panel's rare moments: a press that lands as the tab it was about
 * goes, "Attach a page" pressed before or after it can be, and the question
 * to be sure with nothing but its words.
 */
import { createRawSnippet, flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../src/ui/sidepanel/App.svelte';
import AttachPage from '../../src/ui/components/AttachPage.svelte';
import Confirm from '../../src/ui/components/Confirm.svelte';
import { defaultSettings, type PanelToBg, type Snapshot } from '../../src/shared/internal.ts';
import { button, clear, click, one, send, show, words } from './component-fake.svelte.ts';
import { fakeBrowser } from './page-fake.ts';
import { panelBrowser, settle, snapshot, tab, task, type PanelBrowser } from './panel-world.ts';

let shown: ReturnType<typeof mount> | null = null;
beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  if (shown) void unmount(shown);
  shown = null;
  clear();
  document.body.replaceChildren();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function panel(more: Partial<Snapshot>): Promise<PanelBrowser> {
  const b = panelBrowser();
  shown = mount(App, { target: document.body });
  await settle();
  b.say({ k: 'snapshot', snapshot: snapshot(more) });
  await settle();
  return b;
}

/** The browser names no tab any more, and the press lands after the panel heard it and before it drew. */
async function pressAsTheTabGoes(b: PanelBrowser, id: string): Promise<void> {
  const pressed = button(id);
  const gone = b.front(null);
  await Promise.resolve();
  await Promise.resolve();
  // Still on the page: the panel has the answer and has not drawn it.
  expect(pressed.isConnected).toBe(true);
  expect(one('sidepanel')?.dataset['tab']).toBe('1');
  pressed.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await gone;
}

const asking = { ...defaultSettings(), mode: 'ask' as const };

describe('a press that lands as its tab goes', () => {
  it.each<[string, string, Partial<Snapshot>, PanelToBg['k']]>([
    ['Use Galamay in this chat', 'use-chat', { settings: asking, tabs: [tab({ inUse: false })] }, 'use'],
    ["Send Galamay's instructions again", 'instructions-again', { tabs: [tab()] }, 'again'],
    ['Insert a prompt', 'prompt-insert', { tabs: [tab()], prompts: [{ name: 'fix', line: 'Fix this' }] }, 'insert'],
    ['Check again', 'probe-again', { tabs: [tab({ probeFailed: true })] }, 'probe'],
    ['Stop a task', 'stop', { tabs: [tab()], tasks: [task()] }, 'stop'],
  ])('%s asks nothing of any tab', async (_, id, snap, kind) => {
    const b = await panel(snap);
    // What is set once is in the settings view.
    if (id === 'instructions-again' || id === 'prompt-insert') {
      click('open-settings');
      await settle();
    }
    await pressAsTheTabGoes(b, id);
    expect(b.sent().filter((m) => m.k === kind)).toEqual([]);
    expect(one(id)).toBeNull();
  });
});

describe('"Attach a page" pressed when it cannot do anything', () => {
  function attach(opts: Parameters<typeof fakeBrowser>[0] = {}) {
    const browser = fakeBrowser(opts);
    const sendFile = vi.fn<(name: string, text: string) => Promise<string | null>>(() => Promise.resolve(null));
    show(AttachPage, { site: 'Mock chat', noWay: false, send: sendFile, claim: () => undefined, api: browser.api });
    return { browser, sendFile };
  }
  const forced = (id: string): void => void send(button(id), new MouseEvent('click', { bubbles: true }));

  it('before it is known what the user allowed: the browser is asked nothing', async () => {
    const { browser } = attach();
    forced('attach-page');
    await settle();
    expect(browser.log.filter((l) => l.startsWith('request'))).toEqual([]);
    expect(one('attach-said')).toBeNull();
  });

  it('with no page ticked, or once the list was given up: nothing is read', async () => {
    const { browser, sendFile } = attach();
    await settle();
    click('attach-page');
    await settle();
    forced('attach-chosen');
    const attachChosen = button('attach-chosen');
    (document.querySelector('[data-testid="attach-tab"]') as HTMLInputElement).click();
    flushSync();
    // Both presses before anything is drawn again: the second finds no list.
    button('attach-cancel').click();
    attachChosen.click();
    await settle();
    expect(browser.log.filter((l) => l.startsWith('read'))).toEqual([]);
    expect(sendFile).not.toHaveBeenCalled();
  });
});

describe('a question to be sure with nothing but its words', () => {
  it('offers Cancel first, then a plain button, and shows what else it was given', () => {
    const onconfirm = vi.fn();
    const oncancel = vi.fn();
    show(Confirm, {
      question: 'Sure?',
      confirmLabel: 'Do it',
      onconfirm,
      oncancel,
      testid: 'sure',
      children: createRawSnippet(() => ({ render: () => '<span>Nothing is deleted.</span>' })),
    });
    const [cancel, yes] = [...document.querySelectorAll('button')];
    expect(cancel?.textContent.trim()).toBe('Cancel');
    expect(cancel?.disabled).toBe(false);
    expect(yes?.className).toContain('btn-ink');
    expect(words('sure')).toContain('Nothing is deleted.');
    yes?.click();
    expect(onconfirm).toHaveBeenCalledTimes(1);
    expect(oncancel).not.toHaveBeenCalled();
  });
});
