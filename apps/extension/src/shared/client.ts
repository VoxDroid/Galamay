/**
 * Small facts the extension tells the app about itself and the page:
 * which browser it runs in (`client_info`, sent only after the engine has
 * proven itself), and a conversation's title
 * read from the page's own title (`chat_title`, `chat_ready.title`).
 */
import { CHAT_TITLE_CHARS, CLIENT_BROWSER_CHARS, CLIENT_PLATFORM_CHARS, CLIENT_VERSION_CHARS, type ClientInfo } from './protocol.ts';

interface NavLike {
  userAgent?: string;
  userAgentData?: { brands?: ReadonlyArray<{ brand: string; version: string }>; platform?: string };
  brave?: unknown;
  platform?: string;
}

const cut = (s: string, n: number): string => (s.length > n ? s.slice(0, n) : s);

/** Firefox has no `userAgentData`: its name and major version are in the user agent, its platform in the old `platform` word. */
function firefoxInfo(nav: NavLike): ClientInfo | null {
  if (nav.userAgentData !== undefined) return null;
  const major = /Firefox\/(\d+)/.exec(nav.userAgent ?? '')?.[1];
  if (major === undefined) return null;
  const raw = nav.platform ?? '';
  const platform = /^Win/i.test(raw) ? 'Windows' : /^Mac/i.test(raw) ? 'macOS' : /Linux|X11/i.test(raw) ? 'Linux' : cut(raw, CLIENT_PLATFORM_CHARS);
  return { browser: 'Firefox', browser_version: cut(major, CLIENT_VERSION_CHARS), ...(platform !== '' ? { platform } : {}) };
}

/**
 * The browser by its brand where the browser names one (not the filler
 * brands, not "Chromium" when a real brand is there), Brave by its own
 * marker, Firefox by its user agent, otherwise "Chromium"; the major
 * version; the platform.
 */
export function clientInfo(nav: NavLike): ClientInfo {
  const firefox = firefoxInfo(nav);
  if (firefox !== null) return firefox;
  const brands = (nav.userAgentData?.brands ?? []).filter((b) => !/not.?a.?brand/i.test(b.brand));
  const named = brands.find((b) => b.brand !== 'Chromium') ?? brands.find((b) => b.brand === 'Chromium');
  const chromium = brands.find((b) => b.brand === 'Chromium') ?? named;
  const fromAgent = /Chrom(?:e|ium)\/(\d+)/.exec(nav.userAgent ?? '')?.[1] ?? '';
  let browser = named?.brand ?? 'Chromium';
  if (nav.brave !== undefined) browser = 'Brave';
  else if (browser === 'Google Chrome') browser = 'Chrome';
  else if (browser === 'Microsoft Edge') browser = 'Edge';
  const version = (nav.brave !== undefined ? chromium?.version : named?.version) ?? fromAgent;
  const platform = nav.userAgentData?.platform ?? nav.platform ?? '';
  const major = cut(version.replace(/\..*$/s, ''), CLIENT_VERSION_CHARS);
  const where = cut(platform, CLIENT_PLATFORM_CHARS);
  return {
    browser: cut(browser, CLIENT_BROWSER_CHARS),
    ...(major !== '' ? { browser_version: major } : {}),
    ...(where !== '' ? { platform: where } : {}),
  };
}

/** What a site's own page names look like, so they are never taken for a conversation's title. */
export interface TitleRules {
  /** Exact names (case does not matter) the site gives its pages: "New chat", a site's start page title. */
  noTitle?: readonly string[] | undefined;
  /** A regular expression (case does not matter) for page names that change in their tail, matched from the start of the title. */
  noTitlePattern?: string | undefined;
  /** A regular expression (case does not matter) for what the site puts after a conversation's name: cut off the end. */
  titleTail?: string | undefined;
}

function withoutTail(t: string, tail: string | undefined): string {
  if (tail === undefined || tail === '') return t;
  try {
    return t.replace(new RegExp(`(?:${tail})$`, 'i'), '').trim();
  } catch {
    return t;
  }
}

function ownPageName(t: string, rules: TitleRules | undefined): boolean {
  if (rules === undefined) return false;
  const low = t.toLowerCase();
  if (rules.noTitle?.some((n) => n.replace(/\s+/g, ' ').trim().toLowerCase() === low) === true) return true;
  if (rules.noTitlePattern !== undefined && rules.noTitlePattern !== '') {
    try {
      return new RegExp(rules.noTitlePattern, 'i').test(t);
    } catch {
      // A pattern that does not compile counts as absent.
    }
  }
  return false;
}

/**
 * A conversation's title from the page's title: the site's own name taken
 * off the end (after " - ", " | ", " – " or " — ") or, when that is all
 * there is, nothing. A title that starts with Galamay's own bracket tag
 * (`[galamay `) is Galamay's text, never a title, and neither is one of the
 * site's own page names (`rules`: what the page is called before the
 * conversation has a name of its own), whole or with the site's name taken
 * off. At most 120 characters.
 */
export function titleFrom(docTitle: string, siteNames: readonly string[], rules?: TitleRules): string {
  let t = docTitle.replace(/\s+/g, ' ').trim();
  // A page may take the start of the first message as its title: when that message is Galamay's own text, it is no title.
  if (t.toLowerCase().startsWith('[galamay ')) return '';
  if (ownPageName(t, rules)) return '';
  t = withoutTail(t, rules?.titleTail);
  const names = siteNames.map((n) => n.toLowerCase());
  t = t.replace(/^(.*?)\s+[-|–—]\s+([^-|–—]{1,40})$/, (whole, before: string, after: string) => (names.includes(after.trim().toLowerCase()) ? before.trim() : whole));
  if (names.includes(t.toLowerCase()) || ownPageName(t, rules)) t = '';
  return t.length > CHAT_TITLE_CHARS ? `${t.slice(0, CHAT_TITLE_CHARS - 1)}…` : t;
}

/**
 * The title to tell the app for the page shown now. Where the site puts a
 * chat's id in its address (`hasIds`), a page without one is a new chat and
 * has no title yet, whatever the page is called. Otherwise as `titleFrom`.
 * An empty title is told as "no title", so an old wrong one is cleared.
 */
export function pageTitle(docTitle: string, siteNames: readonly string[], rules: TitleRules | undefined, hasIds: boolean, chatId: string | null): string {
  if (hasIds && chatId === null) return '';
  return titleFrom(docTitle, siteNames, rules);
}
