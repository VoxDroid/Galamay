// @vitest-environment jsdom
/**
 * The side panel's lines to the outside: the port to the background worker,
 * which the browser may stop at any time, what is drawn only once it is in
 * view, and "Attach a page" through the extension API.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { connectBackground } from '../../src/ui/lib/background.ts';
import { seen } from '../../src/ui/lib/seen.ts';
import { keepUnchanged } from '../../src/ui/lib/snapshot.ts';
import { watchSiteAccess } from '../../src/ui/lib/site-access.ts';
import { PAGE_WORDS, attachChosen, browserPages, closeTabList, openTabList, type TabList } from '../../src/ui/lib/attach-page.ts';
import type { BgToPanel, PanelToBg, Snapshot, TaskView } from '../../src/shared/internal.ts';
import type { BrowserApi } from '../../src/shared/browser.ts';
import { fakeBrowser, noClaim } from './page-fake.ts';

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

/** `chrome.runtime.connect`, with each port it made. */
function runtime() {
  const ports: Array<{ sent: unknown[]; say(m: unknown): void; drop(): void; refuse: boolean; closed: boolean }> = [];
  const connect = () => {
    let message: (m: unknown) => void = () => undefined;
    let gone: () => void = () => undefined;
    const port = {
      sent: [] as unknown[],
      refuse: false,
      closed: false,
      say: (m: unknown) => message(m),
      drop: () => gone(),
    };
    ports.push(port);
    return {
      onMessage: { addListener: (l: (m: unknown) => void) => void (message = l) },
      onDisconnect: { addListener: (l: () => void) => void (gone = l) },
      postMessage: (m: unknown) => {
        if (port.refuse) throw new Error('Attempting to use a disconnected port object');
        port.sent.push(m);
      },
      disconnect: () => void (port.closed = true),
    };
  };
  vi.stubGlobal('chrome', { runtime: { connect, lastError: { message: 'gone' } } });
  return ports;
}

const STOP: PanelToBg = { k: 'stop', task: 't1' };

describe('the port to the background worker', () => {
  it('subscribes, then tells what the page still has open, and passes on only what it knows', () => {
    const ports = runtime();
    const got: BgToPanel[] = [];
    connectBackground(
      (m) => got.push(m),
      undefined,
      () => [{ k: 'page_access', id: 'a', open: true }],
    );
    expect(ports[0]?.sent).toEqual([{ k: 'subscribe' }, { k: 'page_access', id: 'a', open: true }]);
    for (const m of [null, 'snapshot', {}, { k: 'eval' }]) ports[0]?.say(m);
    expect(got).toEqual([]);
    for (const k of ['snapshot', 'pair_result', 'refused', 'attach_result']) ports[0]?.say({ k });
    expect(got.map((m) => m.k)).toEqual(['snapshot', 'pair_result', 'refused', 'attach_result']);
  });

  it('reconnects when the worker goes, later each time it goes again, and quickly again once it answers', async () => {
    vi.useFakeTimers();
    const ports = runtime();
    let lost = 0;
    connectBackground(
      () => undefined,
      () => lost++,
    );
    const after = async (ms: number, count: number): Promise<void> => {
      await vi.advanceTimersByTimeAsync(ms - 1);
      expect(ports).toHaveLength(count - 1);
      await vi.advanceTimersByTimeAsync(1);
      expect(ports).toHaveLength(count);
    };
    let n = 1;
    for (const wait of [100, 200, 400, 800, 1600, 3000, 3000]) {
      ports.at(-1)?.drop();
      await after(wait, ++n);
    }
    expect(lost).toBe(7);
    ports.at(-1)?.say({ k: 'snapshot' });
    ports.at(-1)?.drop();
    await after(100, n + 1);
  });

  it('keeps what the user pressed while there is no worker, and sends it to the next one in order', async () => {
    vi.useFakeTimers();
    const ports = runtime();
    const link = connectBackground(() => undefined);
    ports[0]?.drop();
    link.post(STOP);
    link.post({ k: 'undo', task: 't1' });
    await vi.advanceTimersByTimeAsync(100);
    expect(ports[1]?.sent).toEqual([{ k: 'subscribe' }, STOP, { k: 'undo', task: 't1' }]);
  });

  it('keeps a press the dying port did not take', async () => {
    vi.useFakeTimers();
    const ports = runtime();
    const link = connectBackground(() => undefined);
    link.post({ k: 'reconnect' });
    const first = ports[0];
    if (!first) throw new Error('no port');
    first.refuse = true;
    link.post(STOP);
    first.drop();
    await vi.advanceTimersByTimeAsync(100);
    expect(first.sent).toEqual([{ k: 'subscribe' }, { k: 'reconnect' }]);
    expect(ports[1]?.sent).toEqual([{ k: 'subscribe' }, STOP]);
  });

  it('connects no more once closed, also when a reconnection was due', async () => {
    vi.useFakeTimers();
    const ports = runtime();
    let lost = 0;
    const link = connectBackground(
      () => undefined,
      () => lost++,
    );
    ports[0]?.drop();
    link.close();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(ports).toHaveLength(1);

    const second = connectBackground(
      () => undefined,
      () => lost++,
    );
    second.close();
    expect(ports[1]?.closed).toBe(true);
    ports[1]?.drop();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(ports).toHaveLength(2);
    expect(lost).toBe(1);
  });
});

describe('what is drawn once it is in view', () => {
  it('is drawn at once where the browser cannot tell', () => {
    vi.stubGlobal('IntersectionObserver', undefined);
    const shown = vi.fn();
    const action = seen(document.createElement('div'), shown);
    expect(shown).toHaveBeenCalledTimes(1);
    action.destroy();
  });

  it('waits until it comes into view, once', () => {
    let notify: (e: Array<{ isIntersecting: boolean }>) => void = () => undefined;
    const log: string[] = [];
    vi.stubGlobal(
      'IntersectionObserver',
      class {
        constructor(cb: typeof notify) {
          notify = cb;
        }
        observe(): void {
          log.push('observe');
        }
        disconnect(): void {
          log.push('disconnect');
        }
      },
    );
    const action = seen(document.createElement('div'), () => log.push('shown'));
    notify([{ isIntersecting: false }]);
    expect(log).toEqual(['observe']);
    notify([{ isIntersecting: true }]);
    expect(log).toEqual(['observe', 'disconnect', 'shown']);
    action.destroy();
    expect(log.at(-1)).toBe('disconnect');
  });
});

describe('a new snapshot', () => {
  const task = (paths: string[]): TaskView => ({ task: 't', tab: 1, state: 'running', reason: null, cards: [], approval: null, undo: null, error: null, updatedAt: 1, paths });
  const snap = (t: TaskView): Snapshot => ({ tasks: [t] }) as unknown as Snapshot;

  it('is taken as it is the first time', () => {
    const first = snap(task(['a']));
    expect(keepUnchanged(null, first)).toBe(first);
  });

  it('keeps the paths and steps drawn when nothing changed, over and over', () => {
    const card = { id: 'k', call_id: 'c', tool: 'fs.list', summary: 's', status: 'done' as const, reversible: false };
    const paths = ['a'];
    const first = snap({ ...task(paths), cards: [card] });
    let now = first;
    for (let i = 0; i < 2; i++) now = keepUnchanged(now, snap({ ...task(paths), cards: [{ ...card }] }));
    expect(now.tasks[0]?.cards).toBe(first.tasks[0]?.cards);
    expect(now.tasks[0]?.paths).toBe(paths);
  });

  it('takes a task it has not drawn yet as it is', () => {
    const next = snap({ ...task(['a']), task: 'new' });
    expect(keepUnchanged(snap(task(['a'])), next).tasks[0]).toBe(next.tasks[0]);
  });

  it('takes the new paths when their number or one of them changed', () => {
    for (const next of [['a', 'b'], ['b']]) {
      expect(keepUnchanged(snap(task(['a'])), snap(task(next))).tasks[0]?.paths).toEqual(next);
    }
  });
});

describe('the missing sites', () => {
  it('are not told to a page that stopped listening', async () => {
    const api = { missingHostOrigins: () => Promise.resolve(['https://chat.example/*']), watchHostOrigins: () => () => undefined } as unknown as BrowserApi;
    const told: unknown[] = [];
    watchSiteAccess(api, (s) => told.push(s)).stop();
    await Promise.resolve();
    await Promise.resolve();
    expect(told).toEqual([]);
  });
});

describe('"Attach a page" through the extension API', () => {
  function extension() {
    const log: unknown[] = [];
    const listeners = new Map<string, Set<(...a: unknown[]) => void>>();
    const event = (name: string) => {
      const set = new Set<(...a: unknown[]) => void>();
      listeners.set(name, set);
      return { addListener: (l: (...a: unknown[]) => void) => void set.add(l), removeListener: (l: (...a: unknown[]) => void) => void set.delete(l) };
    };
    let manifest: object = { content_scripts: [{ matches: ['https://chat.example/*'] }, {}] };
    vi.stubGlobal('chrome', {
      permissions: {
        request: (p: unknown) => Promise.resolve(log.push(['request', p]) > 0),
        onAdded: event('added'),
        onRemoved: event('removed'),
      },
      tabs: {
        query: (q: unknown) => Promise.resolve([{ id: log.push(['query', q]) }]),
        get: (id: number) => Promise.resolve({ id }),
      },
      scripting: {
        executeScript: (o: { target: unknown; args: unknown }) => {
          log.push(['run', o.target, o.args]);
          return Promise.resolve([{ result: 'read' }]);
        },
      },
      storage: { onChanged: event('stored') },
      runtime: { getManifest: () => manifest },
    });
    return {
      log,
      fire: (name: string, ...a: unknown[]) => listeners.get(name)?.forEach((l) => l(...a)),
      setManifest: (m: object) => (manifest = m),
      listening: () => [...listeners.values()].reduce((n, s) => n + s.size, 0),
    };
  }

  it('asks for what it is told, lists the tabs of this window and reads the one tab', async () => {
    const e = extension();
    await expect(browserPages.request({ permissions: ['tabs'] })).resolves.toBe(true);
    await browserPages.tabs();
    await expect(browserPages.tab(4)).resolves.toEqual({ id: 4 });
    await expect(browserPages.read(4, 10, 20)).resolves.toBe('read');
    expect(e.log).toEqual([
      ['request', { permissions: ['tabs'] }],
      ['query', { currentWindow: true }],
      ['run', { tabId: 4 }, [10, 20]],
    ]);
  });

  it('knows the chat sites from the manifest, so none of them is read', () => {
    const e = extension();
    expect(browserPages.chatMatches()).toEqual(['https://chat.example/*']);
    e.setManifest({});
    expect(browserPages.chatMatches()).toEqual([]);
  });

  it('tells of changed permissions and records, and stops telling', () => {
    const e = extension();
    let changes = 0;
    const stop = browserPages.watch(() => changes++);
    e.fire('added');
    e.fire('removed');
    e.fire('stored', {}, 'local');
    e.fire('stored', {}, 'session');
    expect(changes).toBe(3);
    stop();
    expect(e.listening()).toBe(0);
  });

  it('gives the permissions back when the tabs cannot be listed, and says so', async () => {
    const b = fakeBrowser();
    b.api.tabs = () => Promise.reject(new Error('no'));
    await expect(openTabList(b.api, await b.held(), noClaim)).resolves.toEqual({ error: PAGE_WORDS.noTabs });
    expect(b.extra()).toEqual([]);
  });

  it('takes a question the browser fails for a refusal', async () => {
    const b = fakeBrowser();
    b.api.request = () => Promise.reject(new Error('not now'));
    await expect(openTabList(b.api, await b.held(), noClaim)).resolves.toEqual({ error: PAGE_WORDS.refusedTabs });
  });

  it('lets the panel go of its claim also when the record cannot be read, so the worker can give the access back', async () => {
    const b = fakeBrowser();
    b.access.all = () => Promise.reject(new Error('storage'));
    const claims: boolean[] = [];
    await closeTabList(b.api, 'x', (_, open) => claims.push(open));
    expect(claims).toEqual([false]);
  });

  const chooseAll = async (b: ReturnType<typeof fakeBrowser>, change: (l: TabList) => void = () => undefined) => {
    const list = await openTabList(b.api, await b.held(), noClaim);
    if ('error' in list) throw new Error(list.error);
    change(list);
    return attachChosen(b.api, list, list.choices.slice(0, 1), await b.held(), noClaim);
  };

  it.each([
    ['nothing', undefined],
    ['text', 'page'],
    ['a page without its text', { title: 't', url: 'u', cut: false }],
  ])('attaches nothing when the reader gives %s', async (_what, result) => {
    const b = fakeBrowser({ read: () => Promise.resolve(result) });
    await expect(chooseAll(b)).resolves.toEqual({ error: PAGE_WORDS.notRead('One') });
    expect(b.extra()).toEqual([]);
  });

  it('attaches nothing when the tab is gone at the second look', async () => {
    const b = fakeBrowser();
    b.api.tab = () => Promise.reject(new Error('gone'));
    await expect(chooseAll(b)).resolves.toEqual({ error: PAGE_WORDS.notRead('One') });
  });

  it('attaches nothing from a choice whose address cannot be read', async () => {
    const b = fakeBrowser({ later: (id) => ({ id, url: 'no address' }) });
    const out = await chooseAll(b, (list) => {
      const first = list.choices[0];
      if (first) first.url = 'no address';
    });
    expect(out).toEqual({ error: PAGE_WORDS.moved('One') });
    expect(b.extra()).toEqual([]);
  });
});
