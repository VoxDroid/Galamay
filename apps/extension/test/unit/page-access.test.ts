/**
 * "Attach a page" and its permissions: written down at the click, in the same
 * tick as the question, and given back however it ends: refused, failed, the
 * panel closed at the question, the worker or the browser started again, two
 * windows at once.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AccessKeeper, GRANT_WAIT_MS, START_WAIT_MS } from '../../src/background/access-keeper.ts';
import { PAGES_MAX } from '../../src/shared/attach-page.ts';
import { ORPHAN_MS, accessKey, covers, endAccess, userHeld, type AccessEntry } from '../../src/shared/page-access.ts';
import { PAGE_WORDS, attachChosen, closeTabList, openTabList, type TabList } from '../../src/ui/lib/attach-page.ts';
import { REQUIRED, TABS, fakeBrowser, noClaim } from './page-fake.ts';

afterEach(() => {
  vi.useRealTimers();
});

const NONE = { permissions: [], origins: [] };
type Fake = ReturnType<typeof fakeBrowser>;

async function listOf(b: Fake, claim: (id: string, open: boolean) => void = noClaim): Promise<TabList> {
  const list = await openTabList(b.api, await b.held(), claim);
  if ('error' in list) throw new Error(list.error);
  return list;
}

const run = async (b: Fake, list: TabList) => attachChosen(b.api, list, list.choices, await b.held(), noClaim);

describe('the clicks', () => {
  it('the list: written down and claimed in the same tick as the question, before anything is awaited', async () => {
    const b = fakeBrowser({ answer: () => false });
    const out = openTabList(b.api, NONE, (_, open) => b.log.push(`claim ${String(open)}`));
    expect(b.log).toEqual(['claim true', 'write tabs scripting open', 'request tabs scripting']);
    expect(await out).toEqual({ error: PAGE_WORDS.refusedTabs });
    expect(b.stored.size).toBe(0);
    expect(b.log.at(-1)).toBe('claim false');
  });

  it('the pages: only the chosen origins are asked, written down first, and everything is given back', async () => {
    const b = fakeBrowser();
    const list = await listOf(b);
    b.log.length = 0;
    const out = attachChosen(b.api, list, [list.choices[1] as TabList['choices'][number]], NONE, noClaim);
    expect(b.log).toEqual(['write tabs scripting https://two.example.org/* open', 'request https://two.example.org/*']);
    const done = await out;
    expect(done).toMatchObject({ name: 'page-two.example.org.txt', cut: 0 });
    expect((done as { text: string }).text).toContain('Title: Two\nAddress: https://two.example.org/b\n\ntext 2\n');
    expect(b.extra()).toEqual([]);
    expect(b.stored.size).toBe(0);
  });

  it('refused for the pages: nothing is read, and the list permissions are given back', async () => {
    const b = fakeBrowser({ answer: (p) => p.origins === undefined });
    const list = await listOf(b);
    expect(await run(b, list)).toEqual({ error: PAGE_WORDS.refusedSites });
    expect(b.log.filter((l) => l.startsWith('read'))).toEqual([]);
    expect(b.extra()).toEqual([]);
  });

  it('what the user had allowed before is left as it is, also a broad grant', async () => {
    const b = fakeBrowser({ allowed: ['tabs', 'https://one.example.org/*'] });
    await run(b, await listOf(b));
    expect(b.extra()).toEqual(['https://one.example.org/*', 'tabs']);
    const all = fakeBrowser({ allowed: ['<all_urls>'] });
    await run(all, await listOf(all));
    expect(all.extra()).toEqual(['<all_urls>']);
    expect(all.log.filter((l) => l.startsWith('remove'))).toEqual(['remove tabs scripting']);
  });

  it('covers: a pattern itself and what is broader', () => {
    for (const g of ['https://a.org/*', '<all_urls>', '*://*/*', 'https://*/*', '*://a.org/*']) expect(covers([g], 'https://a.org/*'), g).toBe(true);
    for (const g of ['http://*/*', 'https://b.org/*', 'https://a.org.b.org/*']) expect(covers([g], 'https://a.org/*'), g).toBe(false);
  });

  it('a tab that moved since it was chosen is not read; the part after # does not count', async () => {
    for (const url of ['https://one.example.org/a?q=2#top', 'https://one.example.org/other', 'https://elsewhere.example.org/a?q=1']) {
      const b = fakeBrowser({ later: (id) => (id === 1 ? { id, url, title: 'One' } : undefined) });
      expect(await run(b, await listOf(b)), url).toEqual({ error: PAGE_WORDS.moved('One') });
      expect(b.log.filter((l) => l.startsWith('read'))).toEqual([]);
      expect(b.extra()).toEqual([]);
    }
    const b = fakeBrowser({ later: (id) => (id === 1 ? { id, url: 'https://one.example.org/a?q=1#further', title: 'Renamed' } : undefined) });
    const done = await run(b, await listOf(b));
    // The title and address shown when the user chose are the ones written.
    expect((done as { text: string }).text).toContain('Title: One\nAddress: https://one.example.org/a\n');
  });

  it('a fragment that is a route (#/ or #!) is part of the address; other fragments are not', async () => {
    const at = (url: string) => [{ id: 1, url, title: 'One' }];
    const moved = [
      ['https://one.example.org/a#/inbox', 'https://one.example.org/a#/settings'],
      ['https://one.example.org/a#!/inbox', 'https://one.example.org/a#!/settings'],
      ['https://one.example.org/a#/inbox', 'https://one.example.org/a#top'],
      ['https://one.example.org/a#top', 'https://one.example.org/a#/inbox'],
    ];
    for (const [from = '', to = ''] of moved) {
      const b = fakeBrowser({ tabs: at(from), later: () => at(to)[0] });
      expect(await run(b, await listOf(b)), to).toEqual({ error: PAGE_WORDS.moved('One') });
      expect(b.log.filter((l) => l.startsWith('read'))).toEqual([]);
    }
    const same = fakeBrowser({ tabs: at('https://one.example.org/a#/inbox') });
    expect(await run(same, await listOf(same))).toMatchObject({ cut: 0 });
  });

  it('a route that changed while the page was being read is noticed too', async () => {
    const tabs = [{ id: 1, url: 'https://one.example.org/a#/inbox', title: 'One' }];
    let readStarted = false;
    const b = fakeBrowser({
      tabs,
      read: () => {
        readStarted = true;
        return Promise.resolve({ title: 'x', url: 'https://one.example.org/a', text: 'x', cut: false });
      },
      later: () => (readStarted ? { id: 1, url: 'https://one.example.org/a#/settings', title: 'One' } : tabs[0]),
    });
    expect(await run(b, await listOf(b))).toEqual({ error: PAGE_WORDS.moved('One') });
  });

  it('nor is one that moved while it was being read, or whose window turned out private', async () => {
    const moved = fakeBrowser({ read: () => Promise.resolve({ title: 'x', url: 'https://one.example.org/b', text: 'x', cut: false }) });
    expect(await run(moved, await listOf(moved))).toEqual({ error: PAGE_WORDS.moved('One') });
    const priv = fakeBrowser({ later: (id) => ({ ...TABS.find((t) => t.id === id), incognito: true }) });
    expect(await run(priv, await listOf(priv))).toEqual({ error: PAGE_WORDS.notRead('One') });
    expect(priv.log.filter((l) => l.startsWith('read'))).toEqual([]);
    expect(moved.extra()).toEqual([]);
  });

  it('a page that cannot be read, or never answers, attaches nothing and still gives back', async () => {
    vi.useFakeTimers();
    for (const read of [() => Promise.reject(new Error('no')), () => Promise.resolve(undefined), () => Promise.resolve(null), () => new Promise(() => undefined)]) {
      const b = fakeBrowser({ read });
      const out = run(b, await listOf(b));
      await vi.advanceTimersByTimeAsync(20_000);
      expect(await out).toEqual({ error: PAGE_WORDS.notRead('One') });
      expect(b.extra()).toEqual([]);
      expect(b.stored.size).toBe(0);
    }
  });

  it(`reads at most ${String(PAGES_MAX)} pages`, async () => {
    const tabs = Array.from({ length: 8 }, (_, i) => ({ id: i + 1, url: `https://one.example.org/${String(i)}`, title: 'p' }));
    const b = fakeBrowser({ tabs });
    expect(await run(b, await listOf(b))).toMatchObject({ name: 'pages.txt' });
    expect(b.log.filter((l) => l.startsWith('read'))).toHaveLength(PAGES_MAX);
  });
});

describe('when the panel cannot give back itself', () => {
  const panel = {};

  it('the panel closed at the question: the grant that comes later is taken back', async () => {
    vi.useFakeTimers();
    let answer: (ok: boolean) => void = () => undefined;
    const b = fakeBrowser({ answer: () => new Promise<boolean>((r) => (answer = r)) });
    const keeper = new AccessKeeper(b.access);
    void openTabList(b.api, NONE, (id, open) => keeper.claim(panel, id, open));
    await keeper.left(panel);
    expect([...b.stored.values()].map((e) => e.state)).toEqual(['orphaned']);
    expect(b.extra()).toEqual([]);
    // The user allows it now. (The panel's own code is gone with its page: only the browser's event is left.)
    b.granted.add('tabs');
    b.granted.add('scripting');
    keeper.granted();
    await vi.advanceTimersByTimeAsync(GRANT_WAIT_MS);
    expect(b.extra()).toEqual([]);
    expect(b.stored.size).toBe(0);
    answer(false);
  });

  it('an unanswered question is not remembered for ever', async () => {
    const b = fakeBrowser({ answer: () => new Promise<boolean>(() => undefined) });
    void openTabList(b.api, NONE, noClaim);
    const [key] = [...b.stored.keys()];
    const e = b.stored.get(key as string) as AccessEntry;
    await endAccess(b.access, [(key as string).slice(accessKey('').length)], { orphaned: true, now: e.at + ORPHAN_MS });
    expect(b.stored.size).toBe(0);
  });

  it('the panel closed with the list open: given back when it disconnects', async () => {
    const b = fakeBrowser();
    const keeper = new AccessKeeper(b.access);
    await listOf(b, (id, open) => keeper.claim(panel, id, open));
    await keeper.sweep();
    expect(b.extra()).toEqual(['scripting', 'tabs']);
    await keeper.left(panel);
    expect(b.extra()).toEqual([]);
    expect(b.stored.size).toBe(0);
  });

  it('the worker restarted: a panel still open claims again and keeps it, else it is given back', async () => {
    vi.useFakeTimers();
    const b = fakeBrowser();
    const list = await listOf(b);
    const again = new AccessKeeper(b.access);
    again.started();
    // The panel reconnects a moment later and says what it holds.
    await vi.advanceTimersByTimeAsync(START_WAIT_MS / 2);
    again.claim(panel, list.id, true);
    await vi.advanceTimersByTimeAsync(START_WAIT_MS);
    expect(b.extra()).toEqual(['scripting', 'tabs']);
    const after = new AccessKeeper(b.access);
    after.started();
    await vi.advanceTimersByTimeAsync(START_WAIT_MS);
    expect(b.extra()).toEqual([]);
    expect(b.stored.size).toBe(0);
  });

  it('the browser restarted: what was left is given back and forgotten, but not what the user had allowed', async () => {
    const b = fakeBrowser({ allowed: ['https://one.example.org/*'], answer: (p) => (p.origins ? new Promise<boolean>(() => undefined) : true) });
    const list = await listOf(b);
    void attachChosen(b.api, list, list.choices, await b.held(), noClaim);
    b.granted.add('https://two.example.org/*');
    const after = new AccessKeeper(b.access);
    await after.sweep(true);
    expect(b.extra()).toEqual(['https://one.example.org/*']);
    expect(b.stored.size).toBe(0);
  });

  it('what the extension requires is never removed', async () => {
    const b = fakeBrowser();
    await b.access.set(accessKey('x'), { asked: { permissions: ['storage'], origins: ['https://claude.ai/*'] }, keep: NONE, at: Date.now(), state: 'open' });
    await new AccessKeeper(b.access).sweep(true);
    expect(b.log.filter((l) => l.startsWith('remove'))).toEqual([]);
    expect(b.granted.has('storage') && b.granted.has('https://claude.ai/*')).toBe(true);
  });

  it('the pairing page being open keeps nothing: it claims nothing', async () => {
    const b = fakeBrowser();
    const keeper = new AccessKeeper(b.access);
    const pairing = {};
    await listOf(b, (id, open) => keeper.claim(panel, id, open));
    await keeper.left(panel);
    expect(b.extra()).toEqual([]);
    await keeper.left(pairing);
    expect(b.stored.size).toBe(0);
  });
});

describe('two windows', () => {
  it('neither takes the other’s for the user’s, and the last one to end gives back', async () => {
    const b = fakeBrowser();
    const first = await listOf(b);
    expect(await userHeld(b.access)).toEqual({ permissions: REQUIRED_PERMISSIONS, origins: expect.any(Array) as string[] });
    const second = await listOf(b);
    expect(second.keep).toEqual([]);
    await closeTabList(b.api, first.id, noClaim);
    expect(b.extra()).toEqual(['scripting', 'tabs']);
    await closeTabList(b.api, second.id, noClaim);
    expect(b.extra()).toEqual([]);
  });

  it('also when both end at once, or one panel closes while the other still reads', async () => {
    const b = fakeBrowser();
    const [first, second] = [await listOf(b), await listOf(b)];
    await Promise.all([closeTabList(b.api, first.id, noClaim), closeTabList(b.api, second.id, noClaim)]);
    expect(b.extra()).toEqual([]);

    const c = fakeBrowser();
    const keeper = new AccessKeeper(c.access);
    const [one, two] = [{}, {}];
    await listOf(c, (id, open) => keeper.claim(one, id, open));
    await listOf(c, (id, open) => keeper.claim(two, id, open));
    await keeper.left(one);
    expect(c.extra()).toEqual(['scripting', 'tabs']);
    await keeper.left(two);
    expect(c.extra()).toEqual([]);
  });
});

describe('a grant that comes after its panel closed at either question', () => {
  const late = async (atSites: boolean) => {
    vi.useFakeTimers();
    const b = fakeBrowser({ answer: (p) => (atSites && p.permissions !== undefined ? true : new Promise<boolean>(() => undefined)) });
    const keeper = new AccessKeeper(b.access);
    const claim = (id: string, open: boolean): void => keeper.claim(panel, id, open);
    const panel = {};
    if (atSites) {
      const list = await listOf(b, claim);
      void attachChosen(b.api, list, list.choices, await b.held(), claim);
    } else void openTabList(b.api, NONE, claim);
    await vi.advanceTimersByTimeAsync(0);
    await keeper.left(panel);
    // What was already allowed goes back at once; the question stays remembered.
    expect(b.extra()).toEqual([]);
    expect([...b.stored.values()].map((e) => e.state)).toEqual(['orphaned']);
    for (const g of atSites ? ['https://one.example.org/*', 'https://two.example.org/*'] : ['tabs', 'scripting']) b.granted.add(g);
    keeper.granted();
    await vi.advanceTimersByTimeAsync(GRANT_WAIT_MS);
    expect(b.extra()).toEqual([]);
    expect([...(await userHeld(b.access)).origins]).toEqual(REQUIRED.origins);
  };

  it('the tab list question', async () => {
    await late(false);
  });

  it('the site question, with the tab permissions already given', async () => {
    await late(true);
  });

  it('and one the user allows by hand long after it stays', async () => {
    const b = fakeBrowser({ allowed: ['https://one.example.org/*'] });
    await b.access.set(accessKey('x'), {
      asked: { permissions: [], origins: ['https://one.example.org/*'] },
      keep: NONE,
      at: Date.now() - ORPHAN_MS,
      state: 'orphaned',
    });
    await new AccessKeeper(b.access).sweep();
    expect(b.stored.size).toBe(0);
    expect(b.extra()).toEqual(['https://one.example.org/*']);
  });
});

describe('giving back that does not work at once', () => {
  const open = (origins: string[]): AccessEntry => ({ asked: { permissions: ['tabs'], origins }, keep: NONE, at: Date.now(), state: 'open' });

  it('keeps the entry until what had to go is gone, and takes it at the next sweep', async () => {
    let broken = true;
    const b = fakeBrowser({ allowed: ['tabs', 'https://one.example.org/*'] });
    const remove = b.access.remove.bind(b.access);
    b.access.remove = (p) => (broken ? Promise.reject(new Error('no')) : remove(p));
    await b.access.set(accessKey('x'), open(['https://one.example.org/*']));
    const keeper = new AccessKeeper(b.access);
    await keeper.sweep();
    expect(b.stored.size).toBe(1);
    expect((await userHeld(b.access)).permissions).not.toContain('tabs');
    broken = false;
    await keeper.sweep();
    expect(b.extra()).toEqual([]);
    expect(b.stored.size).toBe(0);
  });

  it('a remove that says false is not taken as done', async () => {
    const b = fakeBrowser({ allowed: ['tabs'] });
    b.access.remove = () => Promise.resolve(false);
    await b.access.set(accessKey('x'), open([]));
    await new AccessKeeper(b.access).sweep(true);
    expect(b.stored.size).toBe(1);
  });

  it('one origin the browser refuses does not stop the others, and a damaged one is left out', async () => {
    const b = fakeBrowser({ allowed: ['tabs', 'https://one.example.org/*', 'https://two.example.org/*'] });
    const remove = b.access.remove.bind(b.access);
    const asked: string[] = [];
    b.access.remove = (p) => {
      asked.push(...p.origins);
      return p.origins.includes('https://one.example.org/*') ? Promise.reject(new Error('one bad')) : remove(p);
    };
    await b.access.set(accessKey('x'), open(['https://one.example.org/*', 'not a pattern', 'https://two.example.org/*']));
    await new AccessKeeper(b.access).sweep();
    expect(b.extra()).toEqual(['https://one.example.org/*']);
    expect(asked).not.toContain('not a pattern');
    expect(b.stored.size).toBe(1);
    b.access.remove = remove;
    await new AccessKeeper(b.access).sweep();
    expect(b.extra()).toEqual([]);
    expect(b.stored.size).toBe(0);
  });

  it('a claim that arrives while storage is being read still counts', async () => {
    const b = fakeBrowser({ allowed: ['tabs'] });
    await b.access.set(accessKey('new'), open([]));
    const keeper = new AccessKeeper(b.access);
    const all = b.access.all.bind(b.access);
    const panel = {};
    b.access.all = async () => {
      const out = await all();
      keeper.claim(panel, 'new', true);
      return out;
    };
    await keeper.sweep();
    expect(b.extra()).toEqual(['tabs']);
    expect(b.stored.size).toBe(1);
  });
});

const REQUIRED_PERMISSIONS = ['storage', 'sidePanel', 'alarms'];
