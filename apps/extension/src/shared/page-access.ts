/**
 * What "Attach a page" asked the browser for, written down so that it is
 * always given back.
 *
 * Each use has one entry in `chrome.storage.local`, written at the click in
 * the same tick as the question to the browser: what is asked, and which part
 * of it the user had allowed before (`keep`). The side panel that asked ends
 * its entry when it is done. An entry no open side panel claims (the panel was
 * closed, or the worker or the browser started again) is ended by the
 * background; one whose question was not answered yet stays, so that a grant
 * that comes later is taken back too.
 *
 * Never removed: what the extension requires, what the user had allowed before
 * (unless Galamay asked for it and has it written down), and what another open
 * side panel is using.
 */

export const ACCESS_PREFIX = 'pageAccess:';
/** An unanswered question is remembered at most this long (and never past a browser start). */
export const ORPHAN_MS = 30 * 60_000;

export interface Access {
  permissions: string[];
  origins: string[];
}

export interface AccessEntry {
  asked: Access;
  /** What of `asked` the user had allowed before: it stays. */
  keep: Access;
  at: number;
  /** `ending`: being given back now. `orphaned`: its panel is gone and the browser's question may still be answered. */
  state: 'open' | 'ending' | 'orphaned';
}

/** The parts of the browser this uses. */
export interface AccessApi {
  set(key: string, entry: AccessEntry): Promise<void>;
  /** Every entry, by key. */
  all(): Promise<Record<string, AccessEntry>>;
  drop(key: string): Promise<void>;
  granted(): Promise<{ permissions?: string[] | undefined; origins?: string[] | undefined }>;
  remove(access: Access): Promise<unknown>;
  /** What the manifest requires. */
  required(): Access;
}

export const accessKey = (id: string): string => `${ACCESS_PREFIX}${id}`;

/** Whether site access `granted` (match patterns) includes `pattern` (`https://host/*`). */
export function covers(granted: readonly string[], pattern: string): boolean {
  const scheme = pattern.slice(0, pattern.indexOf(':'));
  const host = pattern.slice(pattern.indexOf('://') + 3).replace(/\/\*$/, '');
  return granted.some((g) => g === pattern || g === '<all_urls>' || g === '*://*/*' || g === `${scheme}://*/*` || g === `*://${host}/*`);
}

const strings = (x: unknown): string[] => (Array.isArray(x) ? x.filter((s): s is string => typeof s === 'string') : []);
const access = (x: unknown): Access => {
  const a = (typeof x === 'object' && x !== null ? x : {}) as Record<string, unknown>;
  return { permissions: strings(a['permissions']), origins: strings(a['origins']) };
};

/** A stored value as an entry, or null when it is none. */
export function asEntry(x: unknown): AccessEntry | null {
  if (typeof x !== 'object' || x === null) return null;
  const e = x as Record<string, unknown>;
  const state = e['state'];
  if (state !== 'open' && state !== 'ending' && state !== 'orphaned') return null;
  return { asked: access(e['asked']), keep: access(e['keep']), at: typeof e['at'] === 'number' ? e['at'] : 0, state };
}

const without = (list: readonly string[], not: ReadonlySet<string>): string[] => [...new Set(list)].filter((x) => !not.has(x));

/**
 * What the user themself has allowed now: what is granted, less what an entry
 * asked for and the user had not allowed before. Looked at before a click, for
 * the entry's `keep`, so that one window never takes another's for the user's.
 */
export async function userHeld(api: AccessApi): Promise<Access> {
  const granted = await api.granted();
  const entries = Object.values(await api.all());
  const ours = (of: (a: Access) => string[]): Set<string> => new Set(entries.flatMap((e) => without(of(e.asked), new Set(of(e.keep)))));
  return {
    permissions: without(granted.permissions ?? [], ours((a) => a.permissions)),
    origins: without(granted.origins ?? [], ours((a) => a.origins)),
  };
}

/**
 * Gives back what the entries `ids` asked for. `orphaned`: their panel is
 * gone, so an entry of which nothing was granted yet is kept for a while.
 */
export async function endAccess(api: AccessApi, ids: readonly string[], opts: { orphaned?: boolean; now?: number } = {}): Promise<void> {
  const before = await api.all();
  const keys = ids.map(accessKey).filter((k) => before[k] !== undefined);
  if (keys.length === 0) return;
  // Marked first, so that two ending at once do not each leave the other's in place.
  for (const k of keys) {
    const e = before[k];
    if (e) await api.set(k, { ...e, state: 'ending' });
  }
  const entries = await api.all();
  const mine = new Set(keys);
  const list = Object.entries(entries);
  const open = list.filter(([k, e]) => !mine.has(k) && e.state === 'open').map(([, e]) => e);
  const required = api.required();
  const granted = await api.granted();
  const remove: Access = { permissions: [], origins: [] };
  /** Entries of which something was granted. */
  const answered = new Set<string>();
  for (const part of ['permissions', 'origins'] as const) {
    const keep = new Set([...required[part], ...list.flatMap(([, e]) => e.keep[part]), ...open.flatMap((e) => e.asked[part])]);
    const held = new Set(granted[part] ?? []);
    for (const [k, e] of list) {
      if (!mine.has(k)) continue;
      if (e.asked[part].some((x) => held.has(x) && !e.keep[part].includes(x))) answered.add(k);
      for (const x of without(e.asked[part], keep)) if (!remove[part].includes(x)) remove[part].push(x);
    }
  }
  if (remove.permissions.length > 0 || remove.origins.length > 0) await api.remove(remove).catch(() => false);
  const now = opts.now ?? Date.now();
  for (const k of keys) {
    const e = entries[k];
    if (e && opts.orphaned === true && !answered.has(k) && now - e.at < ORPHAN_MS) await api.set(k, { ...e, state: 'orphaned' });
    else await api.drop(k);
  }
}

/**
 * Ends every entry that no open side panel claims. `restarted`: the browser
 * started, so no question is waiting for an answer and nothing is kept.
 */
export async function sweepAccess(api: AccessApi, claimed: ReadonlySet<string>, restarted = false): Promise<void> {
  const ids = Object.keys(await api.all())
    .map((k) => k.slice(ACCESS_PREFIX.length))
    .filter((id) => !claimed.has(id));
  if (ids.length > 0) await endAccess(api, ids, { orphaned: !restarted });
}

/** The extension API as `AccessApi`. */
export const browserAccess: AccessApi = {
  set: (key, entry) => chrome.storage.local.set({ [key]: entry }),
  all: async () => {
    const out: Record<string, AccessEntry> = {};
    for (const [k, v] of Object.entries(await chrome.storage.local.get(null))) {
      const e = k.startsWith(ACCESS_PREFIX) ? asEntry(v) : null;
      if (e) out[k] = e;
    }
    return out;
  },
  drop: (key) => chrome.storage.local.remove(key),
  granted: () => chrome.permissions.getAll(),
  remove: (a) => chrome.permissions.remove(a as chrome.permissions.Permissions),
  required: () => {
    const m = chrome.runtime.getManifest();
    return {
      permissions: [...(m.permissions ?? [])],
      origins: [...(('host_permissions' in m ? (m.host_permissions as string[] | undefined) : undefined) ?? []), ...(m.content_scripts?.flatMap((c) => c.matches ?? []) ?? [])],
    };
  },
};
