// @vitest-environment jsdom
/**
 * Which chats Galamay is used in on a page (src/content/engage.ts): every
 * chat, only the chats the user chose in the side panel, or none. What the
 * adapter does once switched off for a chat is in adapter.test.ts
 * ("switched off").
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Engagement, WATCH_MS, type EngageTarget } from '../../src/content/engage.ts';
import { NOT_IN_USE, SWITCHED_OFF } from '../../src/shared/internal.ts';

interface Fake extends EngageTarget {
  id: string | null;
  /** The words the adapter would refuse with now. */
  offError: string;
  active: boolean[];
}

function setup(id: string | null = 'c1'): { t: Fake; e: Engagement; told: Array<[boolean, string | null, boolean]> } {
  const t: Fake = {
    id,
    active: [],
    offError: SWITCHED_OFF,
    sayOff(words) {
      this.offError = words;
    },
    setActive(on) {
      this.active.push(on);
    },
    chatId() {
      return this.id;
    },
  };
  const told: Array<[boolean, string | null, boolean]> = [];
  const e = new Engagement(t, window, (on, chatId, remember) => told.push([on, chatId, remember]));
  return { t, e, told };
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('every chat', () => {
  it('Galamay works in every chat; the panel buttons do nothing', () => {
    const { t, e, told } = setup();
    e.configure('every', []);
    e.apply();
    expect(t.active.at(-1)).toBe(true);
    e.use(false);
    expect(t.active.at(-1)).toBe(true);
    expect(told.every(([, , remember]) => !remember)).toBe(true);
    e.dispose();
  });
});

describe('off', () => {
  it('Galamay works in no chat, a text from the app is refused as switched off', () => {
    const { t, e } = setup();
    e.configure('off', ['c1']);
    e.apply();
    expect(t.active.at(-1)).toBe(false);
    expect(t.offError).toBe(SWITCHED_OFF);
    e.use(true);
    expect(t.active.at(-1)).toBe(false);
    e.dispose();
  });
});

describe('only when I ask', () => {
  it('a chat not chosen is left alone, refused in its own words, and the page says it is not in use', () => {
    const { t, e, told } = setup();
    e.configure('ask', []);
    e.apply();
    expect(t.active.at(-1)).toBe(false);
    expect(t.offError).toBe(NOT_IN_USE);
    expect(e.inUse).toBe(false);
    expect(told).toEqual([[false, 'c1', false]]);
    e.dispose();
  });

  it('"Use Galamay in this chat" switches it on and remembers the chat; "Stop" switches it off and forgets it', () => {
    const { t, e, told } = setup();
    e.configure('ask', []);
    e.apply();
    e.use(true);
    expect(t.active.at(-1)).toBe(true);
    expect(told.at(-1)).toEqual([true, 'c1', true]);
    e.use(false);
    expect(t.active.at(-1)).toBe(false);
    expect(told.at(-1)).toEqual([false, 'c1', true]);
    e.dispose();
  });

  it('a chat chosen before, in this tab or another, is used when it is opened', () => {
    const { t, e } = setup('c2');
    e.configure('ask', ['c2']);
    e.apply();
    expect(t.active.at(-1)).toBe(true);
    // Another tab of the site stopped using it.
    e.setChosen([]);
    expect(t.active.at(-1)).toBe(false);
    e.setChosen(['c2']);
    expect(t.active.at(-1)).toBe(true);
    e.dispose();
  });

  it('opening another chat leaves Galamay off there; going back to the chosen one switches it on', () => {
    const { t, e } = setup('c1');
    e.configure('ask', ['c1']);
    e.apply();
    t.id = 'c3';
    e.chatChanged('c1', 'c3', false);
    expect(t.active.at(-1)).toBe(false);
    t.id = 'c1';
    e.chatChanged('c3', 'c1', false);
    expect(t.active.at(-1)).toBe(true);
    e.dispose();
  });

  it('while not used, the address is looked at once a second to see a chosen chat opened', async () => {
    const { t, e } = setup('c3');
    e.configure('ask', ['c1']);
    e.apply();
    expect(t.active.at(-1)).toBe(false);
    t.id = 'c1';
    await vi.advanceTimersByTimeAsync(WATCH_MS);
    expect(t.active.at(-1)).toBe(true);
    e.dispose();
  });

  it('a new chat without an id is chosen for the page; it keeps its id once the first message gives it one', () => {
    const { t, e, told } = setup(null);
    e.configure('ask', []);
    e.apply();
    e.use(true);
    expect(t.active.at(-1)).toBe(true);
    expect(told.at(-1)).toEqual([true, null, true]);
    // The first message is sent and the site gives the chat its id: the same conversation.
    t.id = 'new1';
    e.chatChanged(null, 'new1', true);
    expect(t.active.at(-1)).toBe(true);
    expect(told).toContainEqual([true, 'new1', true]);
    expect(e.inUse).toBe(true);
    e.dispose();
  });

  it('a chosen chat without an id ends when the site replaces it (New chat)', () => {
    const { t, e } = setup(null);
    e.configure('ask', []);
    e.apply();
    e.use(true);
    e.chatChanged(null, null, false);
    expect(t.active.at(-1)).toBe(false);
    e.dispose();
  });

  it('switching from every chat to only when I ask leaves every chat not chosen without Galamay', () => {
    const { t, e } = setup('c1');
    e.configure('every', []);
    e.apply();
    expect(t.active.at(-1)).toBe(true);
    e.setMode('ask');
    expect(t.active.at(-1)).toBe(false);
    e.setMode('every');
    expect(t.active.at(-1)).toBe(true);
    e.dispose();
  });
  it('tells the background again after it restarted with this page still open', () => {
    const { e, told } = setup('c2');
    e.configure('ask', ['c2']);
    e.apply();
    expect(told).toEqual([[true, 'c2', false]]);
    // The background forgot: it starts the page as not in use and sends its settings again.
    e.configure('ask', ['c2']);
    e.apply();
    expect(told).toEqual([
      [true, 'c2', false],
      [true, 'c2', false],
    ]);
    e.dispose();
  });
});
