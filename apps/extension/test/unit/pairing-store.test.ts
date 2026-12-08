/** The pairing record in `chrome.storage.local`: one key, unconfirmed keys only while they wait, old records. */
import { describe, expect, it } from 'vitest';
import { OLD_TOKEN_KEY, PAIRING_KEY, UNCONFIRMED_MAX, storagePairing, type StorageArea } from '../../src/background/pairing-store.ts';
import { toHex, type Bytes } from '../../src/shared/auth.ts';

class Area implements StorageArea {
  data: Record<string, unknown> = {};
  get = (keys: string[]): Promise<Record<string, unknown>> =>
    Promise.resolve(Object.fromEntries(keys.filter((k) => k in this.data).map((k) => [k, structuredClone(this.data[k])])));
  set = (items: Record<string, unknown>): Promise<void> => {
    Object.assign(this.data, structuredClone(items));
    return Promise.resolve();
  };
  remove = (keys: string | string[]): Promise<void> => {
    for (const k of typeof keys === 'string' ? [keys] : keys) delete this.data[k];
    return Promise.resolve();
  };
}

const key = (n: number): Bytes => new Uint8Array(32).fill(n);

describe('pairing store', () => {
  it('keeps one key as { version: 3, link_key } and nothing else', async () => {
    const a = new Area();
    const s = storagePairing(a);
    await expect(s.load()).resolves.toEqual({ kind: 'none' });
    await s.save(key(1));
    expect(a.data).toEqual({ [PAIRING_KEY]: { version: 3, link_key: toHex(key(1)) } });
    await expect(s.load()).resolves.toEqual({ kind: 'key', key: key(1) });
  });

  it('keeps a new key beside the earlier one until it is settled either way', async () => {
    const a = new Area();
    const s = storagePairing(a);
    await s.save(key(1));
    await s.addUnconfirmed(key(2));
    expect(a.data[PAIRING_KEY]).toEqual({ version: 3, link_key: toHex(key(1)), unconfirmed: [toHex(key(2))] });
    await expect(s.load()).resolves.toEqual({ kind: 'key', key: key(1), unconfirmed: [key(2)] });
    // The engine did not keep it: dropped, the earlier key alone again.
    await s.dropUnconfirmed(key(2));
    expect(a.data[PAIRING_KEY]).toEqual({ version: 3, link_key: toHex(key(1)) });
    // The engine kept it: it becomes the pairing, the earlier key is gone.
    await s.addUnconfirmed(key(3));
    await s.save(key(3));
    expect(a.data[PAIRING_KEY]).toEqual({ version: 3, link_key: toHex(key(3)) });
  });

  it('holds only unconfirmed keys after a first pairing that was cut off, and nothing once they are dropped', async () => {
    const a = new Area();
    const s = storagePairing(a);
    await s.addUnconfirmed(key(4));
    await expect(s.load()).resolves.toEqual({ kind: 'unconfirmed', unconfirmed: [key(4)] });
    await s.dropUnconfirmed(key(4));
    expect(a.data).toEqual({});
    await expect(s.load()).resolves.toEqual({ kind: 'none' });
  });

  it('keeps at most a few unconfirmed keys, newest last, never the stored key twice', async () => {
    const a = new Area();
    const s = storagePairing(a);
    await s.save(key(1));
    await s.addUnconfirmed(key(1));
    for (let i = 2; i < 2 + UNCONFIRMED_MAX + 2; i++) await s.addUnconfirmed(key(i));
    const got = await s.load();
    expect(got.kind).toBe('key');
    const list = got.kind === 'key' ? (got.unconfirmed ?? []) : [];
    expect(list.map(toHex)).toEqual([4, 5, 6, 7].map((n) => toHex(key(n))));
  });

  it('runs its operations one at a time, in order', async () => {
    const a = new Area();
    const s = storagePairing(a);
    await Promise.all([s.save(key(1)), s.addUnconfirmed(key(2)), s.addUnconfirmed(key(3)), s.dropUnconfirmed(key(2))]);
    await expect(s.load()).resolves.toEqual({ kind: 'key', key: key(1), unconfirmed: [key(3)] });
  });

  it('turns a pairing of link version 1 or 2 into a marker, removing its secret', async () => {
    for (const [data, version] of [
      [{ [OLD_TOKEN_KEY]: 'abc' }, 1],
      [{ [PAIRING_KEY]: { version: 2, link_key: toHex(key(9)) } }, 2],
    ] as const) {
      const a = new Area();
      a.data = structuredClone(data);
      const s = storagePairing(a);
      await expect(s.load()).resolves.toEqual({ kind: 'old' });
      expect(a.data).toEqual({ [PAIRING_KEY]: { version } });
      await expect(s.load()).resolves.toEqual({ kind: 'old' });
      await s.save(key(1));
      expect(a.data).toEqual({ [PAIRING_KEY]: { version: 3, link_key: toHex(key(1)) } });
    }
  });

  it('treats a record it cannot read as no pairing, and unpair removes everything', async () => {
    const a = new Area();
    a.data = { [PAIRING_KEY]: { version: 3, link_key: 'zz', unconfirmed: ['nope', 7] } };
    const s = storagePairing(a);
    await expect(s.load()).resolves.toEqual({ kind: 'none' });
    await s.save(key(1));
    await s.addUnconfirmed(key(2));
    a.data[OLD_TOKEN_KEY] = 'left over';
    await s.clear();
    expect(a.data).toEqual({});
  });
});
