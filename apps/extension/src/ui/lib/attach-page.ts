/**
 * The side panel's side of "Attach a page": asking for the permissions,
 * listing the tabs, reading the chosen ones and giving the permissions back.
 * `openTabList` and `attachChosen` are called from click handlers, and each
 * asks the browser before its first `await` (Firefox takes the question only
 * from inside the click).
 */
import { PAGES_MAX, PAGE_CHARS_MAX, TAB_PERMISSIONS, onChatSite, pagesFile, tabChoices, type OpenTab, type TabChoice } from '../../shared/attach-page.ts';
import { readPage, type PageRead } from '../../shared/read-page.ts';

interface Asked {
  permissions?: string[];
  origins?: string[];
}

/** The parts of the extension API this uses, looked up when used: `scripting` is there only once allowed. */
export interface PageApi {
  request(p: Asked): Promise<boolean>;
  contains(p: Asked): Promise<boolean>;
  remove(p: Asked): Promise<boolean>;
  tabs(): Promise<OpenTab[]>;
  read(tab: number, maxChars: number): Promise<unknown>;
  /** The chat sites Galamay works on, as match patterns. */
  chatMatches(): string[];
}

/** How long one page may take to be read. */
export const READ_MS = 15_000;

/** The background restarted while it was handing the file to the chat. */
export const ATTACH_LOST = 'Galamay restarted before the chat page answered. Look at the message box before trying again.';

export const PAGE_WORDS = {
  refusedTabs: 'Not allowed, so nothing was done. Galamay needs to see your open tabs only while you choose pages.',
  refusedSites: 'Galamay was not allowed to read those pages, so nothing was attached.',
  noTabs: 'The list of tabs could not be read. Nothing was attached.',
  notRead: (title: string): string => `"${title}" could not be read. Nothing was attached.`,
} as const;

export const browserPages: PageApi = {
  request: (p) => chrome.permissions.request(p as chrome.permissions.Permissions),
  contains: (p) => chrome.permissions.contains(p as chrome.permissions.Permissions),
  remove: (p) => chrome.permissions.remove(p as chrome.permissions.Permissions),
  tabs: () => chrome.tabs.query({ currentWindow: true }),
  read: async (tab, maxChars) => (await chrome.scripting.executeScript({ target: { tabId: tab }, func: readPage, args: [maxChars] }))[0]?.result,
  chatMatches: () => chrome.runtime.getManifest().content_scripts?.flatMap((c) => c.matches ?? []) ?? [],
};

const no = (): boolean => false;

/** Gives the permissions for the tab list and the reader back. */
export async function giveBack(api: PageApi): Promise<void> {
  await api.remove({ permissions: [...TAB_PERMISSIONS] }).catch(no);
}

export interface TabList {
  choices: TabChoice[];
  /** Site access the user had given before: it is left as it is. */
  held: ReadonlySet<string>;
}

/** From the click on "Attach a page". */
export function openTabList(api: PageApi): Promise<TabList | { error: string }> {
  const asked = api.request({ permissions: [...TAB_PERMISSIONS] }).catch(no);
  return asked.then(async (allowed) => {
    if (!allowed) return { error: PAGE_WORDS.refusedTabs };
    try {
      const choices = tabChoices(await api.tabs(), api.chatMatches());
      const held = new Set<string>();
      for (const pattern of new Set(choices.map((c) => c.pattern))) {
        if (await api.contains({ origins: [pattern] }).catch(no)) held.add(pattern);
      }
      return { choices, held };
    } catch {
      await giveBack(api);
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

/** The page must still be on the site it was chosen on, and never a chat site. */
function sameSite(page: PageRead, chosen: TabChoice, chatMatches: readonly string[]): boolean {
  try {
    const url = new URL(page.url);
    return `${url.protocol}//${url.hostname}/*` === chosen.pattern && !onChatSite(url, chatMatches);
  } catch {
    return false;
  }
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
  /** How many of the pages were longer than what is taken. */
  cut: number;
}

/**
 * From the click on "Attach": asks for the chosen sites only, reads the
 * pages, and gives every permission back, whatever happened.
 */
export function attachChosen(
  api: PageApi,
  list: TabList,
  chosen: readonly TabChoice[],
  holding: (origins: string[]) => void = () => undefined,
): Promise<PagesRead | { error: string }> {
  const picked = chosen.slice(0, PAGES_MAX);
  const patterns = [...new Set(picked.map((c) => c.pattern))];
  const asked = api.request({ origins: patterns }).catch(no);
  return asked.then(async (allowed) => {
    const given = allowed ? patterns.filter((p) => !list.held.has(p)) : [];
    if (given.length > 0) holding(given);
    try {
      if (!allowed) return { error: PAGE_WORDS.refusedSites };
      const pages: PageRead[] = [];
      for (const c of picked) {
        const page = await within(READ_MS, api.read(c.id, PAGE_CHARS_MAX)).then(pageRead, () => null);
        if (page === null || !sameSite(page, c, api.chatMatches())) return { error: PAGE_WORDS.notRead(c.title) };
        pages.push(page);
      }
      return { ...pagesFile(pages), cut: pages.filter((p) => p.cut).length };
    } finally {
      if (given.length > 0) {
        await api.remove({ origins: given }).catch(no);
        holding([]);
      }
      await giveBack(api);
    }
  });
}
