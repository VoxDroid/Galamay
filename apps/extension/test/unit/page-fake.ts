/** A browser for the "Attach a page" tests: stored entries, permissions, tabs and pages, in memory. */
import type { OpenTab } from '../../src/shared/attach-page.ts';
import { covers, userHeld, type Access, type AccessApi, type AccessEntry } from '../../src/shared/page-access.ts';
import type { PageApi } from '../../src/ui/lib/attach-page.ts';

export const CHAT = ['https://claude.ai/*', 'http://127.0.0.1/*'];
export const REQUIRED: Access = { permissions: ['storage', 'sidePanel', 'alarms'], origins: [...CHAT] };

export interface FakeOptions {
  /** What the browser's question is answered with; a promise leaves it open. */
  answer?: (p: { permissions?: string[]; origins?: string[] }) => boolean | Promise<boolean>;
  /** What the user had allowed before. */
  allowed?: string[];
  tabs?: OpenTab[];
  /** What the tab is at the second look, else as listed. */
  later?: (id: number) => OpenTab | undefined;
  read?: (tab: number) => Promise<unknown>;
}

export const TABS: OpenTab[] = [
  { id: 1, url: 'https://one.example.org/a?q=1#top', title: 'One' },
  { id: 2, url: 'https://two.example.org/b', title: 'Two' },
];

const isOrigin = (s: string): boolean => s.includes('://') || s === '<all_urls>';

export function fakeBrowser(opts: FakeOptions = {}) {
  const log: string[] = [];
  const stored = new Map<string, AccessEntry>();
  const granted = new Set<string>([...REQUIRED.permissions, ...REQUIRED.origins, ...(opts.allowed ?? [])]);
  const tabs = opts.tabs ?? TABS;

  const access: AccessApi = {
    set: (key, value) => {
      log.push(`write ${[...value.asked.permissions, ...value.asked.origins].join(' ')} ${value.state}`);
      stored.set(key, structuredClone(value));
      return Promise.resolve();
    },
    all: () => Promise.resolve(Object.fromEntries([...stored].map(([k, v]) => [k, structuredClone(v)]))),
    drop: (key) => {
      stored.delete(key);
      return Promise.resolve();
    },
    granted: () => Promise.resolve({ permissions: [...granted].filter((g) => !isOrigin(g)), origins: [...granted].filter(isOrigin) }),
    remove: (p) => {
      const names = [...p.permissions, ...p.origins];
      log.push(`remove ${names.join(' ')}`);
      for (const n of names) granted.delete(n);
      return Promise.resolve(true);
    },
    required: () => REQUIRED,
  };

  const api: PageApi = {
    access,
    request: (p) => {
      const names = [...(p.permissions ?? []), ...(p.origins ?? [])];
      log.push(`request ${names.join(' ')}`);
      return Promise.resolve((opts.answer ?? (() => true))(p)).then((ok) => {
        // A site a broader grant already covers is allowed without a new one.
        if (ok) for (const n of names) if (!(isOrigin(n) && covers([...granted], n))) granted.add(n);
        return ok;
      });
    },
    tabs: () => {
      log.push('tabs');
      return Promise.resolve(tabs);
    },
    tab: (id) => {
      const now = opts.later?.(id) ?? tabs.find((t) => t.id === id);
      return now ? Promise.resolve(now) : Promise.reject(new Error('gone'));
    },
    read: (tab) => {
      log.push(`read ${String(tab)}`);
      const url = new URL(tabs.find((t) => t.id === tab)?.url ?? 'https://x.invalid/');
      return (opts.read ?? (() => Promise.resolve({ title: 'as read', url: `${url.origin}${url.pathname}`, text: `text ${String(tab)}`, cut: false })))(tab);
    },
    chatMatches: () => CHAT,
    watch: () => () => undefined,
  };

  return {
    api,
    access,
    log,
    stored,
    granted,
    /** What of the optional things is allowed now. */
    extra: (): string[] => [...granted].filter((g) => !REQUIRED.permissions.includes(g) && !REQUIRED.origins.includes(g)).sort(),
    held: (): Promise<Access> => userHeld(access),
  };
}

export const noClaim = (): void => undefined;
