/**
 * What "Attach a page" asked the browser for, written down so that it is
 * always given back.
 *
 * Each use has one entry in `chrome.storage.local`, written at the click in
 * the same tick as the question to the browser: what is asked, and which part
 * of it the user had allowed before (`keep`). The side panel that asked ends
 * its entry when it is done. An entry no open side panel claims (the panel was
 * closed, or the worker or the browser started again) is ended by the
 * background; one that still has something unanswered stays, so that a grant
 * that comes later is taken back too. An entry goes only once what had to be
 * removed is seen to be gone.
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
  /** What of `asked` has been seen allowed: the rest may still be answered. */
  given?: string[];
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
  return { asked: access(e['asked']), keep: access(e['keep']), at: typeof e['at'] === 'number' ? e['at'] : 0, given: strings(e['given']), state };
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

/** A match pattern the browser takes; anything else (a damaged entry) is left out of what is removed. */
const PATTERN = /^(?:\*|https?):\/\/(?:\*|(?:\*\.)?[^/*\s]+)\/\*$/;
const usable = (part: keyof Access, names: readonly string[]): string[] => (part === 'origins' ? names.filter((o) => o === '<all_urls>' || PATTERN.test(o)) : [...names]);

/** Removes `access`; when the browser does not take it as a whole, one by one, so that one refusal does not stop the others. */
async function removeAccess(api: AccessApi, access: Access): Promise<void> {
  const all = await api.remove(access).then(
    (r) => r !== false,
    () => false,
  );
  if (all) return;
  const one = (a: Access): Promise<unknown> => api.remove(a).catch(() => false);
  for (const p of access.permissions) await one({ permissions: [p], origins: [] });
  for (const o of access.origins) await one({ permissions: [], origins: [o] });
}

/**
 * Gives back what the entries `ids` asked for. An entry of which something is
 * still allowed afterwards stays, for the next sweep. `orphaned`: their panel
 * is gone, so an entry with something not allowed yet is kept for a while.
 */
export async function endAccess(api: AccessApi, ids: readonly string[], opts: { orphaned?: boolean; now?: number } = {}): Promise<void> {
  const before = await api.all();
  const now = opts.now ?? Date.now();
  // A question remembered too long is forgotten first: what is allowed by then, the user has allowed by hand.
  const expired = (e: AccessEntry): boolean => e.state === 'orphaned' && now - e.at >= ORPHAN_MS;
  const ours: Array<readonly [string, AccessEntry]> = [];
  for (const k of ids.map(accessKey)) {
    const e = before[k];
    if (e === undefined) continue;
    if (expired(e)) await api.drop(k);
    else ours.push([k, e]);
  }
  if (ours.length === 0) return;
  // Marked first, so that two ending at once do not each leave the other's in place.
  for (const [k, e] of ours) await api.set(k, { ...e, state: 'ending' });
  const entries = await api.all();
  const mine = new Set(ours.map(([k]) => k));
  const list = Object.entries(entries);
  const open = list.filter(([k, e]) => !mine.has(k) && e.state === 'open').map(([, e]) => e);
  const required = api.required();
  const granted = await api.granted();
  const parts = ['permissions', 'origins'] as const;
  const stays: Record<keyof Access, ReadonlySet<string>> = { permissions: new Set(), origins: new Set() };
  const remove: Access = { permissions: [], origins: [] };
  for (const part of parts) {
    stays[part] = new Set([...required[part], ...list.flatMap(([, e]) => e.keep[part]), ...open.flatMap((e) => e.asked[part])]);
    remove[part] = usable(part, without(list.flatMap(([k, e]) => (mine.has(k) ? e.asked[part] : [])), stays[part]));
  }
  if (remove.permissions.length > 0 || remove.origins.length > 0) await removeAccess(api, remove);
  const left = await api.granted();
  const latest = await api.all();
  for (const k of mine) {
    const e = latest[k];
    // Written again meanwhile (its panel asked for more): it is that panel's once more.
    if (!e || e.state !== 'ending') continue;
    const given = new Set([...(e.given ?? []), ...parts.flatMap((part) => e.asked[part].filter((x) => (granted[part] ?? []).includes(x)))]);
    const still = parts.some((part) => usable(part, without(e.asked[part], stays[part])).some((x) => (left[part] ?? []).includes(x)));
    const unanswered = parts.some((part) => usable(part, without(e.asked[part], new Set(e.keep[part]))).some((x) => !given.has(x)));
    if (still) await api.set(k, { ...e, given: [...given] });
    else if (opts.orphaned === true && unanswered && now - e.at < ORPHAN_MS) await api.set(k, { ...e, given: [...given], state: 'orphaned' });
    else await api.drop(k);
  }
}

/**
 * Ends every entry that no open side panel claims. `claimed` is asked after
 * the entries are read, so that one written and claimed just now stays.
 * `restarted`: the browser started, so no question is waiting for an answer.
 */
export async function sweepAccess(api: AccessApi, claimed: () => ReadonlySet<string>, restarted = false): Promise<void> {
  const keys = Object.keys(await api.all());
  const held = claimed();
  const ids = keys.map((k) => k.slice(ACCESS_PREFIX.length)).filter((id) => !held.has(id));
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
