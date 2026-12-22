/**
 * The conversation's title on its way to the app: read from the page's
 * title (held 1.5 s), kept by the background, and told for the chat's
 * current `chat` value whenever the tab is live and the chat is in use,
 * also when the title was read before the chat was in use, and again for a
 * new session. Seen live on Gemini and AI Studio: the title was in the tab,
 * and the app never had it.
 */
import { describe, expect, it } from 'vitest';
import { Announcer, type AnnouncedTab } from '../../src/background/announce.ts';
import { TITLE_HOLD_MS, TITLE_LOOK_MS, TitleWatch } from '../../src/content/title.ts';
import { aiStudioProvider } from '../../src/providers/aistudio.ts';
import { geminiProvider } from '../../src/providers/gemini.ts';
import { titleFrom } from '../../src/shared/client.ts';
import type { Outgoing } from '../../src/shared/protocol.ts';

const namesOf = (p: { name: string; titleNames?: string[] }): string[] => [p.name, ...(p.titleNames ?? [])];

describe('titleFrom on the two sites', () => {
  it('reads the title of an AI Studio chat and of a Gemini chat', () => {
    expect(titleFrom('Galamay Tool Integration Instructions | Google AI Studio', namesOf(aiStudioProvider))).toBe('Galamay Tool Integration Instructions');
    expect(titleFrom('Trip-Plan 2 - Google Gemini', namesOf(geminiProvider))).toBe('Trip-Plan 2');
    expect(titleFrom('Google AI Studio', namesOf(aiStudioProvider))).toBe('');
    expect(titleFrom('Google Gemini', namesOf(geminiProvider))).toBe('');
  });
});

describe('TitleWatch: a title is told once it has held, even when the page is looked at every second', () => {
  /** Looks at the title every `every` ms from `from` to `to`, as the content script does; the titles told, with when. */
  function run(w: TitleWatch, titleAt: (t: number) => string, from: number, to: number, every: number): Array<[number, string]> {
    const told: Array<[number, string]> = [];
    for (let t = from; t <= to; t += every) {
      const x = w.look(titleAt(t), t);
      if (x !== null) told.push([t, x]);
    }
    return told;
  }

  it('tells a title that stays for 1.5 s, once, whatever the look interval (1 s used to start the wait again at each look)', () => {
    for (const every of [TITLE_LOOK_MS, 1000]) {
      const told = run(new TitleWatch(), (t) => (t < 4000 ? '' : 'Something'), 0, 20_000, every);
      // The empty title of a new chat first, then the real one, each once.
      expect(told.map((x) => x[1])).toEqual(['', 'Something']);
      const late = (told[1]?.[0] ?? 0) - 4000;
      expect(late).toBeGreaterThanOrEqual(TITLE_HOLD_MS);
      expect(late).toBeLessThanOrEqual(TITLE_HOLD_MS + every);
    }
  });

  it('does not tell a title that changes before it has held', () => {
    const told = run(new TitleWatch(), (t) => `title ${String(Math.floor(t / 1000))}`, 0, 5000, 500);
    expect(told).toEqual([]);
  });

  it('tells a title that went away and came back, and nothing while it is unchanged', () => {
    const w = new TitleWatch();
    expect(run(w, () => 'A', 0, 3000, 500).map((x) => x[1])).toEqual(['A']);
    expect(run(w, () => 'A', 3500, 9000, 500)).toEqual([]);
    expect(run(w, () => 'B', 9500, 12_000, 500).map((x) => x[1])).toEqual(['B']);
  });

  it('tells the title shown again after a reset (another conversation, or a page the background has forgotten)', () => {
    const w = new TitleWatch();
    expect(run(w, () => 'A', 0, 3000, 500).map((x) => x[1])).toEqual(['A']);
    w.reset();
    expect(run(w, () => 'A', 3500, 6000, 500).map((x) => x[1])).toEqual(['A']);
  });
});

describe('Announcer: the app has the current title of the chat whenever the tab is live and in use', () => {
  function setup(): {
    a: Announcer;
    sent: Outgoing[];
    use: { active: boolean; gen: number; up: boolean };
    tab: AnnouncedTab;
    titles: () => Array<[string, string, string]>;
  } {
    const sent: Outgoing[] = [];
    const use = { active: false, gen: 1, up: true };
    const a = new Announcer({
      generation: () => use.gen,
      send: (m) => {
        if (!use.up) return null;
        sent.push(m);
        return `id${String(sent.length)}`;
      },
      active: () => use.active,
      providerName: () => 'Google Gemini',
    });
    const tab: AnnouncedTab = { tab: 7, provider: 'gemini', state: 'ready', chat: 'sess-1', chatId: null };
    const titles = (): Array<[string, string, string]> =>
      sent.flatMap((m) => (m.type === 'chat_ready' ? [['chat_ready', m.chat, m.title ?? '(none)'] as [string, string, string]] : m.type === 'chat_title' ? [['chat_title', m.chat, m.title] as [string, string, string]] : []));
    return { a, sent, use, tab, titles };
  }

  it('says only when a site has no way to attach files, so a site that has one sends nothing new', () => {
    const sent: Outgoing[] = [];
    const mk = (can: boolean | undefined): Announcer =>
      new Announcer({
        generation: () => 1,
        send: (m) => {
          sent.push(m);
          return 'id';
        },
        active: () => false,
        providerName: () => 'Some Site',
        ...(can === undefined ? {} : { canAttach: () => can }),
      });
    const tab: AnnouncedTab = { tab: 7, provider: 'some', state: 'ready', chat: 'c-1', chatId: null };
    mk(true).announce(tab);
    mk(undefined).announce({ ...tab, tab: 8 });
    mk(false).announce({ ...tab, tab: 9 });
    const flags = sent.map((m) => (m.type === 'chat_ready' ? ('can_attach' in m ? m.can_attach : 'absent') : 'other'));
    expect(flags).toEqual(['absent', 'absent', false]);
  });

  it('tells the app whether the site has given the chat an id, also for one that kept its first name', () => {
    const sent: Outgoing[] = [];
    const a = new Announcer({
      generation: () => 1,
      send: (m) => {
        sent.push(m);
        return 'id';
      },
      active: () => false,
      providerName: () => undefined,
    });
    a.announce({ tab: 7, provider: 'some', state: 'ready', chat: 'sess-2', chatId: null });
    a.announce({ tab: 7, provider: 'some', state: 'ready', chat: 'sess-1', chatId: 'abc' });
    expect(sent.map((m) => (m.type === 'chat_ready' ? [m.chat, m.no_id] : m.type))).toEqual([
      ['sess-2', true],
      ['sess-1', false],
    ]);
    // The site's id itself stays in the browser.
    expect(JSON.stringify(sent)).not.toContain('abc');
  });

  it('the lost case: the title is read before the chat is in use; when it becomes in use the app is told', () => {
    const { a, use, tab, titles } = setup();
    a.announce(tab);
    // The page tells its title (after the first turn); Galamay is not used in this chat yet: nothing goes out.
    tab.title = 'Trip-Plan 2';
    a.announce(tab);
    expect(titles()).toEqual([['chat_ready', 'sess-1', '(none)']]);
    // The user chooses the chat: the page says "in use", and the background announces again.
    use.active = true;
    a.announce(tab);
    expect(titles()).toEqual([
      ['chat_ready', 'sess-1', '(none)'],
      ['chat_title', 'sess-1', 'Trip-Plan 2'],
    ]);
    // Told once: a state that did not change, or the same title again, sends nothing more.
    a.announce(tab);
    a.announce(tab);
    expect(titles()).toHaveLength(2);
  });

  it('a title read while in use is told at once, for the chat the app has; a new title replaces it', () => {
    const { a, use, tab, titles } = setup();
    use.active = true;
    a.announce(tab);
    tab.title = 'First';
    a.announce(tab);
    tab.title = 'Second';
    a.announce(tab);
    expect(titles()).toEqual([
      ['chat_ready', 'sess-1', '(none)'],
      ['chat_title', 'sess-1', 'First'],
      ['chat_title', 'sess-1', 'Second'],
    ]);
  });

  it('a title read before the chat is announced goes with chat_ready', () => {
    const { a, use, tab, titles } = setup();
    use.active = true;
    tab.title = 'Early';
    a.announce(tab);
    expect(titles()).toEqual([['chat_ready', 'sess-1', 'Early']]);
    a.announce(tab);
    expect(titles()).toHaveLength(1);
  });

  it('never for a chat Galamay is not used in: not in chat_ready, not in chat_title', () => {
    const { a, tab, titles } = setup();
    tab.title = 'Private';
    a.announce(tab);
    tab.state = 'busy';
    a.announce(tab);
    tab.title = 'Private 2';
    a.announce(tab);
    expect(titles().every((x) => x[2] === '(none)' && x[0] === 'chat_ready')).toBe(true);
    expect(JSON.stringify(titles())).not.toContain('Private');
  });

  it('after the chat changes: the old title is not the new chat\'s, the new one is told for the new chat', () => {
    const { a, use, tab, titles } = setup();
    use.active = true;
    tab.title = 'Old chat';
    a.announce(tab);
    // The background drops the title when the chat changes (follow in index.ts), then announces.
    tab.chat = 'sess-2';
    delete tab.title;
    a.announce(tab);
    tab.title = 'New chat';
    a.announce(tab);
    expect(titles()).toEqual([
      ['chat_ready', 'sess-1', 'Old chat'],
      ['chat_ready', 'sess-2', '(none)'],
      ['chat_title', 'sess-2', 'New chat'],
    ]);
  });

  it('the same title in two chats is told for each', () => {
    const { a, use, tab, titles } = setup();
    use.active = true;
    tab.title = 'Same';
    a.announce(tab);
    tab.chat = 'sess-2';
    a.announce(tab);
    expect(titles()).toEqual([
      ['chat_ready', 'sess-1', 'Same'],
      ['chat_ready', 'sess-2', 'Same'],
    ]);
  });

  it('a title that went away is told as empty, once', () => {
    const { a, use, tab, titles } = setup();
    use.active = true;
    tab.title = 'Named';
    a.announce(tab);
    tab.title = '';
    a.announce(tab);
    a.announce(tab);
    expect(titles()).toEqual([
      ['chat_ready', 'sess-1', 'Named'],
      ['chat_title', 'sess-1', ''],
    ]);
  });

  it('a new session: the app knows nothing, so chat_ready carries the title again', () => {
    const { a, use, tab, titles } = setup();
    use.active = true;
    tab.title = 'Kept';
    a.announce(tab);
    use.gen = 2;
    a.announce(tab);
    expect(titles()).toEqual([
      ['chat_ready', 'sess-1', 'Kept'],
      ['chat_ready', 'sess-1', 'Kept'],
    ]);
    a.clear();
    a.announce(tab);
    expect(titles()).toHaveLength(3);
  });

  it('a send that did not go out is tried again at the next announce', () => {
    const { a, use, tab, titles } = setup();
    use.active = true;
    a.announce(tab);
    tab.title = 'Later';
    use.up = false;
    a.announce(tab);
    expect(titles()).toHaveLength(1);
    use.up = true;
    a.announce(tab);
    expect(titles()).toEqual([
      ['chat_ready', 'sess-1', '(none)'],
      ['chat_title', 'sess-1', 'Later'],
    ]);
  });

  it('a page reloaded with the chat and state the app has adds nothing; a restarted worker, a new session and a closed tab each tell the chat again', () => {
    const { a, sent, use, tab } = setup();
    use.active = true;
    a.announce(tab);
    // The page reloads and says hello again: same chat, same state, same session.
    a.announce({ ...tab });
    a.announce({ ...tab });
    expect(sent.filter((m) => m.type === 'chat_ready')).toHaveLength(1);
    // The service worker restarted: a fresh announcer knows nothing of what was told before, so the chat is told at its first hello.
    const fresh = setup();
    fresh.use.active = true;
    fresh.a.announce(fresh.tab);
    expect(fresh.sent.filter((m) => m.type === 'chat_ready')).toHaveLength(1);
    // The page said hello with a state that differs from the one told: the app learns the new state.
    a.announce({ ...tab, state: 'busy' });
    const states = sent.flatMap((m) => (m.type === 'chat_ready' ? [m.state] : []));
    expect(states).toEqual(['ready', 'busy']);
  });

  it('a closed tab is announced again from the start', () => {
    const { a, use, tab, titles } = setup();
    use.active = true;
    tab.title = 'T';
    a.announce(tab);
    a.forget(tab.tab);
    a.announce(tab);
    expect(titles()).toEqual([
      ['chat_ready', 'sess-1', 'T'],
      ['chat_ready', 'sess-1', 'T'],
    ]);
  });
});
