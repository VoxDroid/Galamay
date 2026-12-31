/**
 * The browser around the side panel and the pairing page, for tests that
 * mount a whole page: the port to the background that the test drives, the
 * tabs, the permissions, the storage, and snapshots to send through it. Every
 * message is copied on the way, as a real port copies it.
 */
import { flushSync } from 'svelte';
import { vi } from 'vitest';
import { defaultSettings, type BgToPanel, type PanelToBg, type Snapshot, type TabView, type TaskView } from '../../src/shared/internal.ts';
import type { CallPreview, Card } from '../../src/shared/protocol.ts';

export interface FakePort {
  name: string;
  posted: PanelToBg[];
  closed: boolean;
  say(m: unknown): void;
  drop(): void;
}

type Listener = (...args: unknown[]) => void;

function event() {
  const set = new Set<Listener>();
  return {
    set,
    addListener: (l: Listener) => void set.add(l),
    removeListener: (l: Listener) => void set.delete(l),
    fire: (...args: unknown[]) => {
      for (const l of [...set]) l(...args);
    },
  };
}

export interface BrowserOptions {
  /** The tab in front at the start; null when the query finds none. */
  tab?: number | null;
  /** What the browser's permission question is answered with. */
  allow?: boolean;
  /** Chat sites the manifest asks for as host permissions (Firefox). */
  hosts?: string[];
  /** The tabs of the window, for "Attach a page". */
  tabs?: Array<{ id: number; url: string; title: string }>;
  /** The address of the tab in front, as the browser gives it for a chat site, and whether it still loads. */
  url?: string;
  status?: 'loading' | 'complete';
  /** The content script match patterns of the manifest. */
  matches?: string[];
}

export function panelBrowser(opts: BrowserOptions = {}) {
  const ports: FakePort[] = [];
  let front: number | null = opts.tab === undefined ? 1 : opts.tab;
  const granted = new Set<string>();
  const stored: Record<string, unknown> = {};
  const activated = event();
  const focused = event();
  const added = event();
  const removed = event();
  const changed = event();
  const updated = event();
  let address = { url: opts.url, status: opts.status ?? 'complete' };
  const reload = vi.fn(() => Promise.resolve());
  const create = vi.fn(() => Promise.resolve({ id: 99 }));
  let allow = opts.allow ?? true;
  const request = vi.fn((p: { permissions?: string[]; origins?: string[] }) => {
    if (allow) for (const n of [...(p.permissions ?? []), ...(p.origins ?? [])]) granted.add(n);
    return Promise.resolve(allow);
  });
  const openOptionsPage = vi.fn(() => Promise.resolve());
  const read = vi.fn(({ target }: { target: { tabId: number } }) => {
    const url = new URL(opts.tabs?.find((t) => t.id === target.tabId)?.url ?? 'https://none.invalid/');
    return Promise.resolve([{ result: { title: 'as read', url: `${url.origin}${url.pathname}`, text: `text of ${String(target.tabId)}`, cut: false } }]);
  });
  const chromeFake = {
    runtime: {
      id: 'x',
      getURL: (path: string) => `chrome-extension://x/${path}`,
      getManifest: () => ({ version: '9.8.7', host_permissions: opts.hosts ?? [], content_scripts: opts.matches ? [{ matches: opts.matches }] : [] }),
      openOptionsPage,
      connect: ({ name }: { name: string }) => {
        const message = event();
        const gone = event();
        const port: FakePort = {
          name,
          posted: [],
          closed: false,
          say: (m) => message.fire(structuredClone(m)),
          drop: () => gone.fire(),
        };
        ports.push(port);
        return {
          onMessage: message,
          onDisconnect: gone,
          postMessage: (m: PanelToBg) => port.posted.push(structuredClone(m)),
          disconnect: () => void (port.closed = true),
        };
      },
    },
    tabs: {
      onActivated: activated,
      onUpdated: updated,
      reload,
      create,
      query: (q: { active?: boolean }) =>
        Promise.resolve(q.active === true ? (front === null ? [] : [{ id: front, ...address }]) : (opts.tabs ?? [])),
      get: (id: number) => Promise.resolve(opts.tabs?.find((t) => t.id === id) ?? (address.url === undefined ? undefined : { id, ...address })),
    },
    windows: { onFocusChanged: focused },
    scripting: { executeScript: read },
    permissions: {
      request,
      contains: (p: { origins?: string[] }) => Promise.resolve((p.origins ?? []).every((o) => granted.has(o))),
      getAll: () =>
        Promise.resolve({
          permissions: [...granted].filter((g) => !g.includes('://')),
          origins: [...granted].filter((g) => g.includes('://')),
        }),
      remove: (p: { permissions?: string[]; origins?: string[] }) => {
        for (const n of [...(p.permissions ?? []), ...(p.origins ?? [])]) granted.delete(n);
        return Promise.resolve(true);
      },
      onAdded: added,
      onRemoved: removed,
    },
    storage: {
      local: {
        get: (key: string | null) => Promise.resolve(structuredClone(key === null ? stored : { [key]: stored[key] })),
        set: (v: Record<string, unknown>) => Promise.resolve(void Object.assign(stored, structuredClone(v))),
        remove: (key: string) => {
          delete stored[key];
          return Promise.resolve();
        },
      },
      onChanged: changed,
    },
  };
  vi.stubGlobal('chrome', chromeFake);

  const last = (): FakePort => {
    const p = ports.at(-1);
    if (!p) throw new Error('the page has not connected');
    return p;
  };

  return {
    ports,
    last,
    granted,
    request,
    openOptionsPage,
    activated,
    focused,
    updated,
    reload,
    create,
    /** The tab in front went to another address, or finished loading. */
    async navigate(url: string | undefined, status: 'loading' | 'complete' = 'complete', id: number | null = front): Promise<void> {
      address = { url, status };
      updated.fire(id);
      await settle();
    },
    /** The user brings another tab to the front. */
    async front(tab: number | null, how: 'activated' | 'focused' = 'activated'): Promise<void> {
      front = tab;
      (how === 'activated' ? activated : focused).fire();
      await settle();
    },
    answerPermission(yes: boolean): void {
      allow = yes;
    },
    /** A message from the background to the page. */
    say(m: BgToPanel): void {
      last().say(m);
      flushSync();
    },
    /** What the page sent, over every connection, without the subscriptions. */
    sent: (): PanelToBg[] => ports.flatMap((p) => p.posted).filter((m) => m.k !== 'subscribe'),
  };
}

export type PanelBrowser = ReturnType<typeof panelBrowser>;

/** Lets every promise that is due run (with fake timers), then draws. */
export async function settle(): Promise<void> {
  for (let i = 0; i < 6; i++) await vi.advanceTimersByTimeAsync(0);
  flushSync();
}

export const tab = (more: Partial<TabView> = {}): TabView => ({
  tab: 1,
  activity: null,
  provider: 'mock',
  providerName: 'Mock chat',
  state: 'ready',
  live: true,
  problems: [],
  notes: [],
  inUse: true,
  processes: null,
  limits: null,
  ...more,
});

export const task = (more: Partial<TaskView> = {}): TaskView => ({
  task: 't1',
  tab: 1,
  state: 'running',
  reason: null,
  cards: [],
  approval: null,
  undo: null,
  error: null,
  updatedAt: 1,
  session: 'S',
  ...more,
});

export const card = (more: Partial<Card> = {}): Card => ({ id: 't1:1:a', call_id: 'a', tool: 'fs.write', summary: 'Write a.txt', status: 'done', reversible: true, ...more });

/** A call that creates a file: one press allows it. Its preview token is its own. */
export const call = (id: string, more: Partial<CallPreview> = {}): CallPreview => ({
  call_id: id,
  tool: 'fs.write',
  summary: `Write ${id}.txt`,
  risk: 'write',
  reversible: true,
  reason: 'You ask before writes',
  effects: [{ op: 'write', path: `/home/u/${id}.txt` }],
  preview: id.repeat(43).slice(0, 43),
  ...more,
});

export const remove = (id: string): CallPreview =>
  call(id, { tool: 'fs.delete', summary: `Delete ${id}`, risk: 'delete', reversible: false, effects: [{ op: 'delete', path: `/home/u/${id}` }] });

export const waiting = (calls: CallPreview[], more: Partial<TaskView> = {}): TaskView =>
  task({ state: 'waiting_approval', approval: { calls, sent: {}, session: 'S' }, ...more });

export const snapshot = (more: Partial<Snapshot> = {}): Snapshot => ({
  link: { kind: 'connected', port: 47615, appVersion: '1.2.3', pathStyle: 'posix' },
  settings: defaultSettings(),
  build: 'development',
  providers: [{ id: 'mock', name: 'Mock chat' }],
  tabs: [tab()],
  tasks: [],
  lastError: null,
  dropped: 0,
  pathStyle: 'posix',
  waiting: 0,
  notices: [],
  session: 'S',
  approvalMode: 'manual',
  appSettings: null,
  prompts: [],
  modePending: false,
  modeNote: null,
  ...more,
});
