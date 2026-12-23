/**
 * Failures the background's small parts meet: the browser refusing to give
 * back an access, the app cutting a file into wrong parts, and a key dropped
 * when none is stored.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AccessKeeper, GRANT_WAIT_MS } from '../../src/background/access-keeper.ts';
import { ATTACH_WORDS, fetchFile, type AskPart } from '../../src/background/attachments.ts';
import { storagePairing, type StorageArea } from '../../src/background/pairing-store.ts';
import { accessKey, type AccessApi, type AccessEntry } from '../../src/shared/page-access.ts';
import { ATTACHMENT_PART_BYTES } from '../../src/shared/protocol.ts';

afterEach(() => {
  vi.useRealTimers();
});

/** A browser with one access allowed for "Attach a page", whose store of entries can be made to fail. */
function browser() {
  const world = { broken: true, removed: [] as string[] };
  const entries = new Map<string, AccessEntry>([
    [accessKey('a'), { asked: { permissions: [], origins: ['https://example.com/*'] }, keep: { permissions: [], origins: [] }, at: 0, given: [], state: 'open' }],
  ]);
  let origins = ['https://example.com/*'];
  const api: AccessApi = {
    set: (k, e) => Promise.resolve(void entries.set(k, e)),
    all: () => (world.broken ? Promise.reject(new Error('the store cannot be read')) : Promise.resolve(Object.fromEntries(entries))),
    drop: (k) => Promise.resolve(void entries.delete(k)),
    granted: () => Promise.resolve({ permissions: [], origins }),
    remove: (a) => {
      world.removed.push(...a.origins);
      origins = origins.filter((o) => !a.origins.includes(o));
      return Promise.resolve(true);
    },
    required: () => ({ permissions: [], origins: [] }),
  };
  return { api, world };
}

describe('giving back what "Attach a page" asked for', () => {
  it('a sweep that fails is not the end of it: the next one gives the access back', async () => {
    vi.useFakeTimers();
    const { api, world } = browser();
    const keeper = new AccessKeeper(api);
    const panel = {};
    keeper.claim(panel, 'a', true);
    // The panel goes while the store cannot be read: nothing is thrown at the worker.
    await expect(keeper.left(panel)).resolves.toBeUndefined();
    expect(world.removed).toEqual([]);
    world.broken = false;
    keeper.granted();
    await vi.advanceTimersByTimeAsync(GRANT_WAIT_MS);
    expect(world.removed).toEqual(['https://example.com/*']);
  });
});

describe('a file the app sends in parts', () => {
  const b64 = (bytes: number): string => Buffer.alloc(bytes).toString('base64');

  it('refuses a part of the wrong size before the last, and asks for no more', async () => {
    const asked: number[] = [];
    const ask: AskPart = (_id, offset) => {
      asked.push(offset);
      return Promise.resolve({ data: b64(10), last: false });
    };
    const file = { id: 'f', name: 'a.txt', mime: 'text/plain', bytes: ATTACHMENT_PART_BYTES * 2, sha256: '0'.repeat(64) };
    await expect(fetchFile(file, ask)).rejects.toThrow(ATTACH_WORDS.mismatch);
    expect(asked).toEqual([0]);
  });
});

describe('a file the app sends in a broken part', () => {
  it('refuses data that is not base64', async () => {
    const file = { id: 'f', name: 'a.txt', mime: 'text/plain', bytes: 3, sha256: '0'.repeat(64) };
    await expect(fetchFile(file, () => Promise.resolve({ data: '!!!', last: true }))).rejects.toThrow(ATTACH_WORDS.mismatch);
  });
});

describe('dropping a key that waits to be confirmed', () => {
  it('writes nothing when no pairing is stored any more', async () => {
    const written: unknown[] = [];
    const area: StorageArea = {
      get: () => Promise.resolve({}),
      set: (items) => Promise.resolve(void written.push(items)),
      remove: (keys) => Promise.resolve(void written.push(keys)),
    };
    await storagePairing(area).dropUnconfirmed(new Uint8Array(32));
    expect(written).toEqual([]);
  });
});
