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

/**
 * The browser by its brand where the browser names one (not the filler
 * brands, not "Chromium" when a real brand is there), Brave by its own
 * marker, otherwise "Chromium"; the major version; the platform.
 */
export function clientInfo(nav: NavLike): ClientInfo {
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
  const major = cut(version.split('.')[0] ?? '', CLIENT_VERSION_CHARS);
  const where = cut(platform, CLIENT_PLATFORM_CHARS);
  return {
    browser: cut(browser, CLIENT_BROWSER_CHARS),
    ...(major !== '' ? { browser_version: major } : {}),
    ...(where !== '' ? { platform: where } : {}),
  };
}

/**
 * A conversation's title from the page's title: the site's own name taken
 * off the end (after " - ", " | ", " – " or " — ") or, when that is all
 * there is, nothing. At most 120 characters.
 */
export function titleFrom(docTitle: string, siteNames: readonly string[]): string {
  let t = docTitle.replace(/\s+/g, ' ').trim();
  const names = siteNames.map((n) => n.toLowerCase());
  const m = /^(.*?)\s+[-|–—]\s+([^-|–—]{1,40})$/.exec(t);
  if (m && names.includes((m[2] ?? '').trim().toLowerCase())) t = (m[1] ?? '').trim();
  if (names.includes(t.toLowerCase())) t = '';
  return t.length > CHAT_TITLE_CHARS ? `${t.slice(0, CHAT_TITLE_CHARS - 1)}…` : t;
}
