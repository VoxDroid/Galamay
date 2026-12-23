/**
 * The record of what "Attach a page" asked the browser for, read back from a
 * storage that may hold anything, and the browser as this record sees it
 * (page-access.test.ts has the clicks and the sweeps).
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accessKey, asEntry, browserAccess, endAccess, userHeld, type Access, type AccessApi, type AccessEntry } from '../../src/shared/page-access.ts';

const NOTHING = { permissions: [], origins: [] };
const SITE = 'https://one.example.org/*';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('a stored entry', () => {
  it('keeps only names that are text, and counts as written at the start of time when it says no time', () => {
    const got = asEntry({ state: 'open', asked: { permissions: ['tabs', 7], origins: null }, keep: null, given: 'tabs' });
    expect(got).toEqual({ state: 'open', asked: { permissions: ['tabs'], origins: [] }, keep: NOTHING, at: 0, given: [] });
  });

  it.each([null, undefined, 'open', 7, {}, { state: 'done' }])('%j is no entry', (x) => {
    expect(asEntry(x)).toBeNull();
  });
});

/** An access record in memory; `granted` leaves a part out when nothing of it is allowed. */
function memory(entries: Record<string, AccessEntry>, allowed: Access = NOTHING) {
  const stored = new Map(Object.entries(entries));
  const held = new Set([...allowed.permissions, ...allowed.origins]);
  const api: AccessApi = {
    set: (key, entry) => {
      stored.set(key, structuredClone(entry));
      return Promise.resolve();
    },
    all: () => Promise.resolve(Object.fromEntries([...stored].map(([k, v]) => [k, structuredClone(v)]))),
    drop: (key) => {
      stored.delete(key);
      return Promise.resolve();
    },
    granted: () => Promise.resolve({}),
    remove: (a) => {
      for (const n of [...a.permissions, ...a.origins]) held.delete(n);
      return Promise.resolve(true);
    },
    required: () => NOTHING,
  };
  return { api, stored };
}

const entry = (over: Partial<AccessEntry> = {}): AccessEntry => ({ asked: { permissions: ['tabs'], origins: [SITE] }, keep: NOTHING, at: 0, state: 'open', ...over });

describe('giving access back', () => {
  it('takes nothing for the user’s own when the browser tells of no grants at all', async () => {
    const { api } = memory({});
    expect(await userHeld(api)).toEqual(NOTHING);
  });

  it('forgets an entry of which the browser shows nothing allowed', async () => {
    const { api, stored } = memory({ [accessKey('a')]: entry() });
    await endAccess(api, ['a', 'unknown'], { now: 1 });
    expect(stored.size).toBe(0);
  });

  it('leaves an entry to its panel when that panel wrote it again meanwhile', async () => {
    const { api, stored } = memory({ [accessKey('a')]: entry() });
    const remove = api.remove.bind(api);
    api.remove = async (a) => {
      await api.set(accessKey('a'), entry({ at: 5 }));
      return remove(a);
    };
    await endAccess(api, ['a'], { now: 1 });
    expect(stored.get(accessKey('a'))).toMatchObject({ state: 'open', at: 5 });
  });

  it('does not write back an entry that was dropped meanwhile', async () => {
    const { api, stored } = memory({ [accessKey('a')]: entry() });
    const remove = api.remove.bind(api);
    api.remove = async (a) => {
      await api.drop(accessKey('a'));
      return remove(a);
    };
    await endAccess(api, ['a'], { orphaned: true, now: 1 });
    expect(stored.size).toBe(0);
  });
});

/** The extension API the record lives in. */
function chromeWith(manifest: object) {
  const stored: Record<string, unknown> = { theme: 'dark', 'pageAccess:bad': { state: '?' } };
  const removed: unknown[] = [];
  vi.stubGlobal('chrome', {
    storage: {
      local: {
        set: (o: Record<string, unknown>) => {
          Object.assign(stored, o);
          return Promise.resolve();
        },
        get: () => Promise.resolve({ ...stored }),
        remove: (k: string) => {
          delete stored[k];
          return Promise.resolve();
        },
      },
    },
    permissions: {
      getAll: () => Promise.resolve({ permissions: ['storage'], origins: [] }),
      remove: (p: unknown) => Promise.resolve(removed.push(p) > 0),
    },
    runtime: { getManifest: () => manifest },
  });
  return { stored, removed };
}

describe('the record in the browser', () => {
  it('writes, reads and drops its own entries only', async () => {
    const { stored } = chromeWith({});
    await browserAccess.set(accessKey('a'), entry());
    expect(Object.keys(await browserAccess.all())).toEqual([accessKey('a')]);
    await browserAccess.drop(accessKey('a'));
    expect(await browserAccess.all()).toEqual({});
    expect(stored['theme']).toBe('dark');
  });

  it('asks the browser what is allowed and hands it what to take back', async () => {
    const { removed } = chromeWith({});
    expect(await browserAccess.granted()).toEqual({ permissions: ['storage'], origins: [] });
    await browserAccess.remove({ permissions: ['tabs'], origins: [] });
    expect(removed).toEqual([{ permissions: ['tabs'], origins: [] }]);
  });

  it('never gives back what the manifest requires: permissions, hosts and the chat sites', () => {
    chromeWith({ permissions: ['storage'], host_permissions: ['http://127.0.0.1/*'], content_scripts: [{ matches: ['https://chat.example/*'] }, {}] });
    expect(browserAccess.required()).toEqual({ permissions: ['storage'], origins: ['http://127.0.0.1/*', 'https://chat.example/*'] });
  });

  it('requires nothing where the manifest names nothing', () => {
    chromeWith({});
    expect(browserAccess.required()).toEqual(NOTHING);
    chromeWith({ host_permissions: undefined });
    expect(browserAccess.required()).toEqual(NOTHING);
  });
});
