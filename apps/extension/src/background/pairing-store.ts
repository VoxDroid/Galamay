/**
 * The pairing as kept in `chrome.storage.local` (docs/protocol.md section 2).
 *
 * The record is `{ version: 3, link_key: <64 hex digits> }`, plus
 * `unconfirmed: [<64 hex digits>, …]` only while a newer key from a pairing
 * whose last step was cut off waits to be checked: the engine may have kept
 * that key or the earlier one ("Pending pairing"). The next session
 * exchange tells which, from the engine's own proof, and the record goes
 * back to one key. An unconfirmed key is written right before the `prove`
 * that would make the engine keep it, so a worker that stops at any later
 * moment finds it again, and it is removed as soon as the answer is known.
 *
 * Neither the code nor anything else from the exchange is stored. A record
 * of link version 1 or 2 (a token, or a key made from one) is of no use to
 * an engine of version 3: its secret is removed and a marker
 * `{ version: 1 | 2 }` is kept, so the user is asked to pair again.
 */
import { fromHex, toHex, type Bytes } from '../shared/auth.ts';
import type { PairingStore, StoredPairing } from './link.ts';

/** The pairing record. */
export const PAIRING_KEY = 'galamay.pairing';
/** Where link version 1 kept its token. Read once, to tell the user to pair again. */
export const OLD_TOKEN_KEY = 'galamay.token';
/**
 * Most unconfirmed keys kept at once. One is the usual case; more only when
 * several pairings in a row were cut off after `prove` before any session
 * exchange could check them. The oldest goes first.
 */
export const UNCONFIRMED_MAX = 4;

/** The part of `chrome.storage.local` used here. */
export interface StorageArea {
  get(keys: string[]): Promise<Record<string, unknown>>;
  set(items: Record<string, unknown>): Promise<void>;
  remove(keys: string | string[]): Promise<void>;
}

interface Record3 {
  key: Bytes | null;
  unconfirmed: Bytes[];
}

function hexKey(v: unknown): Bytes | null {
  if (typeof v !== 'string') return null;
  const k = fromHex(v);
  return k !== null && k.length === 32 ? k : null;
}

function sameKey(a: Bytes, b: Bytes): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

/** A version 3 record, or null for anything else. Entries that do not decode are left out. */
function read3(rec: Record<string, unknown> | null): Record3 | null {
  if (rec?.['version'] !== 3) return null;
  const key = hexKey(rec['link_key']);
  const list = Array.isArray(rec['unconfirmed']) ? (rec['unconfirmed'] as unknown[]) : [];
  const unconfirmed: Bytes[] = [];
  for (const v of list.slice(-UNCONFIRMED_MAX)) {
    const k = hexKey(v);
    if (k && !(key && sameKey(k, key)) && !unconfirmed.some((u) => sameKey(u, k))) unconfirmed.push(k);
  }
  return key === null && unconfirmed.length === 0 ? null : { key, unconfirmed };
}

function toStored(r: Record3): StoredPairing {
  if (r.key) return r.unconfirmed.length > 0 ? { kind: 'key', key: r.key, unconfirmed: r.unconfirmed } : { kind: 'key', key: r.key };
  return { kind: 'unconfirmed', unconfirmed: r.unconfirmed };
}

function write3(r: Record3): Record<string, unknown> {
  const out: Record<string, unknown> = { version: 3 };
  if (r.key) out['link_key'] = toHex(r.key);
  if (r.unconfirmed.length > 0) out['unconfirmed'] = r.unconfirmed.map(toHex);
  return out;
}

/** The pairing store over a storage area. Its operations run one at a time, in order. */
export function storagePairing(area: StorageArea): PairingStore {
  let queue: Promise<unknown> = Promise.resolve();
  const serial = <T>(fn: () => Promise<T>): Promise<T> => {
    const run = queue.then(fn, fn);
    queue = run.catch(() => {});
    return run;
  };

  const record = async (): Promise<Record<string, unknown> | null> => {
    const got = await area.get([PAIRING_KEY]);
    const p = got[PAIRING_KEY];
    return typeof p === 'object' && p !== null && !Array.isArray(p) ? (p as Record<string, unknown>) : null;
  };

  /** Writes the record, or removes it when nothing is left. */
  const put = async (r: Record3): Promise<void> => {
    if (r.key === null && r.unconfirmed.length === 0) await area.remove(PAIRING_KEY);
    else await area.set({ [PAIRING_KEY]: write3(r) });
  };

  return {
    load: () =>
      serial(async () => {
        const got = await area.get([PAIRING_KEY, OLD_TOKEN_KEY]);
        const p = got[PAIRING_KEY];
        const rec = typeof p === 'object' && p !== null && !Array.isArray(p) ? (p as Record<string, unknown>) : null;
        const r = read3(rec);
        if (r) return toStored(r);
        if (typeof got[OLD_TOKEN_KEY] === 'string' || (rec?.['version'] === 2 && 'link_key' in rec)) {
          // The secret is of no use any more: remove it, keep a marker.
          await area.set({ [PAIRING_KEY]: { version: rec?.['version'] === 2 ? 2 : 1 } });
          await area.remove(OLD_TOKEN_KEY);
          return { kind: 'old' };
        }
        if (rec?.['version'] === 1 || rec?.['version'] === 2) return { kind: 'old' };
        return { kind: 'none' };
      }),
    save: (key) =>
      serial(async () => {
        await area.set({ [PAIRING_KEY]: write3({ key, unconfirmed: [] }) });
        await area.remove(OLD_TOKEN_KEY);
      }),
    addUnconfirmed: (key) =>
      serial(async () => {
        const r = read3(await record()) ?? { key: null, unconfirmed: [] };
        if (r.key && sameKey(r.key, key)) return;
        const rest = r.unconfirmed.filter((u) => !sameKey(u, key));
        await put({ key: r.key, unconfirmed: [...rest, key].slice(-UNCONFIRMED_MAX) });
      }),
    dropUnconfirmed: (key) =>
      serial(async () => {
        const r = read3(await record());
        if (!r) return;
        await put({ key: r.key, unconfirmed: r.unconfirmed.filter((u) => !sameKey(u, key)) });
      }),
    clear: () => serial(() => area.remove([PAIRING_KEY, OLD_TOKEN_KEY])),
  };
}
