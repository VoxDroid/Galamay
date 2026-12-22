/**
 * The side panel's side of "Attach a page": asking for the permissions,
 * listing the tabs, reading the chosen ones and giving the permissions back.
 * `openTabList` and `attachChosen` are called from click handlers, and each
 * asks the browser before its first `await` (Firefox takes the question only
 * from inside the click). What is asked is written down in the same tick
 * (src/shared/page-access.ts), so that it is given back even if the panel is
 * closed before the answer.
 */
import { PAGES_MAX, PAGE_CHARS_MAX, TAB_PERMISSIONS, onChatSite, pagesFile, tabChoices, type OpenTab, type ReadTab, type TabChoice } from '../../shared/attach-page.ts';
import { accessKey, browserAccess, covers, endAccess, type Access, type AccessApi, type AccessEntry } from '../../shared/page-access.ts';
import type { PanelToBg } from '../../shared/internal.ts';
import { readPage, type PageRead } from '../../shared/read-page.ts';
import { tr } from '../../generated/i18n/tr.ts';

interface Asked {
  permissions?: string[];
  origins?: string[];
}

/** The parts of the extension API this uses, looked up when used: `scripting` is there only once allowed. */
export interface PageApi {
  access: AccessApi;
  request(p: Asked): Promise<boolean>;
  tabs(): Promise<OpenTab[]>;
  /** One tab as it is now. */
  tab(id: number): Promise<OpenTab>;
  read(tab: number, maxChars: number, budgetMs: number): Promise<unknown>;
  /** The chat sites Galamay works on, as match patterns. */
  chatMatches(): string[];
  /** Calls `changed` when what is allowed or written down changes; returns what stops that. */
  watch(changed: () => void): () => void;
}

/** Tells the background that this panel has (`open`) or has ended an entry. */
export type Claim = (id: string, open: boolean) => void;

/** How long one page may take to be read, and how long the reader itself walks before it stops. */
export const READ_MS = 15_000;
export const READ_BUDGET_MS = 5_000;

/** The background restarted while it was handing the file to the chat. */
export const ATTACH_LOST = tr('Galamay restarted before the chat page answered. Look at the message box before trying again.');

export const PAGE_WORDS = {
  refusedTabs: tr('Not allowed, so nothing was done. Galamay needs to see your open tabs only while you choose pages.'),
  refusedSites: tr('Galamay was not allowed to read those pages, so nothing was attached.'),
  noTabs: tr('The list of tabs could not be read. Nothing was attached.'),
  notRead: (title: string): string => tr('"{title}" could not be read. Nothing was attached.', { title }),
  moved: (title: string): string => tr('"{title}" is no longer at the address it had when you chose it, so it was not read. Nothing was attached.', { title }),
} as const;

export const browserPages: PageApi = {
  access: browserAccess,
  request: (p) => chrome.permissions.request(p as chrome.permissions.Permissions),
  tabs: () => chrome.tabs.query({ currentWindow: true }),
  tab: (id) => chrome.tabs.get(id),
  read: async (tab, maxChars, budgetMs) => (await chrome.scripting.executeScript({ target: { tabId: tab }, func: readPage, args: [maxChars, budgetMs] }))[0]?.result,
  chatMatches: () => chrome.runtime.getManifest().content_scripts?.flatMap((c) => c.matches ?? []) ?? [],
  watch: (changed) => {
    const onStored = (_: unknown, area: string): void => {
      if (area === 'local') changed();
    };
    chrome.permissions.onAdded.addListener(changed);
    chrome.permissions.onRemoved.addListener(changed);
    chrome.storage.onChanged.addListener(onStored);
    return () => {
      chrome.permissions.onAdded.removeListener(changed);
      chrome.permissions.onRemoved.removeListener(changed);
      chrome.storage.onChanged.removeListener(onStored);
    };
  },
};

const no = (): boolean => false;

export interface TabList {
  /** The name of the entry that holds what was asked. */
  id: string;
  /** What of the tab permissions the user had allowed before. */
  keep: string[];
  choices: TabChoice[];
}

const entry = (asked: Access, keep: Access): AccessEntry => ({ asked, keep, at: Date.now(), state: 'open' });

/** Gives back what the list asked for. */
export async function closeTabList(api: PageApi, id: string, claim: Claim): Promise<void> {
  await endAccess(api.access, [id]).catch(no);
  claim(id, false);
}

/** What a background that started again is told: the permission entries this panel has open. */
export const claimsAgain = (claimed: Iterable<string>): PanelToBg[] => [...claimed].map((id) => ({ k: 'page_access', id, open: true }));

/** From the click on "Attach a page". `held`: what the user themself has allowed (`userHeld`), looked up before the click. */
export function openTabList(api: PageApi, held: Access, claim: Claim): Promise<TabList | { error: string }> {
  const id = crypto.randomUUID();
  const asked = [...TAB_PERMISSIONS] as string[];
  const keep = asked.filter((p) => held.permissions.includes(p));
  // Written down and claimed in the same tick as the question.
  claim(id, true);
  const written = api.access.set(accessKey(id), entry({ permissions: asked, origins: [] }, { permissions: keep, origins: [] })).catch(no);
  const answer = api.request({ permissions: asked }).catch(no);
  return answer.then(async (allowed) => {
    await written;
    if (!allowed) {
      await closeTabList(api, id, claim);
      return { error: PAGE_WORDS.refusedTabs };
    }
    try {
      return { id, keep, choices: tabChoices(await api.tabs(), api.chatMatches()) };
    } catch {
      await closeTabList(api, id, claim);
      return { error: PAGE_WORDS.noTabs };
    }
  });
}

function pageRead(x: unknown): PageRead | null {
  if (typeof x !== 'object' || x === null) return null;
  const p = x as Record<string, unknown>;
  const ok = typeof p['title'] === 'string' && typeof p['url'] === 'string' && typeof p['text'] === 'string' && typeof p['cut'] === 'boolean';
  return ok ? (x as PageRead) : null;
}

const address = (url: string): URL | null => {
  try {
    return new URL(url);
  } catch {
    return null;
  }
};

/** The address as it says which page a tab shows: the part after `#` counts only when it is a route (`#/`, `#!`). */
function pageAddress(url: string): string {
  const at = url.indexOf('#');
  return at < 0 || url[at + 1] === '/' || url[at + 1] === '!' ? url : url.slice(0, at);
}

function within<T>(ms: number, p: Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('too long')), ms);
    p.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

export interface PagesRead {
  name: string;
  text: string;
  /** How many of the pages were not read to their end. */
  cut: number;
}

/** Reads one chosen tab, only while it is still where it was chosen. */
async function readTab(api: PageApi, c: TabChoice): Promise<ReadTab | { error: string }> {
  const look = async (): Promise<string | null> => {
    const now = await api.tab(c.id).catch(() => null);
    return now === null || now.incognito === true || typeof now.url !== 'string' ? null : now.url;
  };
  const there = await look();
  if (there === null) return { error: PAGE_WORDS.notRead(c.title) };
  if (pageAddress(there) !== pageAddress(c.url)) return { error: PAGE_WORDS.moved(c.title) };
  const page = await within(READ_MS, api.read(c.id, PAGE_CHARS_MAX, READ_BUDGET_MS)).then(pageRead, () => null);
  if (page === null) return { error: PAGE_WORDS.notRead(c.title) };
  // The tab and the page are asked again: it may have moved between the two.
  const after = await look();
  if (after === null || pageAddress(after) !== pageAddress(c.url)) return { error: PAGE_WORDS.moved(c.title) };
  const chosen = address(c.url);
  if (chosen === null || page.url !== `${chosen.origin}${chosen.pathname}` || onChatSite(chosen, api.chatMatches())) return { error: PAGE_WORDS.moved(c.title) };
  return { title: c.title, address: c.address, text: page.text, cut: page.cut };
}

/**
 * From the click on "Attach": asks for the chosen sites only, reads the
 * pages, and gives every permission back, whatever happened.
 */
export function attachChosen(api: PageApi, list: TabList, chosen: readonly TabChoice[], held: Access, claim: Claim): Promise<PagesRead | { error: string }> {
  const picked = chosen.slice(0, PAGES_MAX);
  const patterns = [...new Set(picked.map((c) => c.pattern))];
  const permissions = [...TAB_PERMISSIONS] as string[];
  claim(list.id, true);
  const written = api.access
    .set(accessKey(list.id), entry({ permissions, origins: patterns }, { permissions: list.keep, origins: patterns.filter((p) => covers(held.origins, p)) }))
    .catch(no);
  const answer = api.request({ origins: patterns }).catch(no);
  return answer.then(async (allowed) => {
    try {
      await written;
      if (!allowed) return { error: PAGE_WORDS.refusedSites };
      const pages: ReadTab[] = [];
      for (const c of picked) {
        const page = await readTab(api, c);
        if ('error' in page) return page;
        pages.push(page);
      }
      return { ...pagesFile(pages), cut: pages.filter((p) => p.cut).length };
    } finally {
      await closeTabList(api, list.id, claim);
    }
  });
}
