/**
 * The chat sites the extension tells the app about (docs/protocol.md section
 * 3, `sites`), and the rule that makes an address safe for the app to open:
 * `https`, on one of the site's own origins, and only the characters of a
 * plain path and query. The app checks the same rule again on its side.
 */
import { SITE_URL_CHARS, type SiteEntry } from './protocol.ts';
import type { ProviderSpec } from '../providers/spec.ts';

/** An origin of a site: `https://`, a lower-case host name with a dot, and an optional port. */
export function siteOriginOk(origin: string): boolean {
  if (origin.length > SITE_URL_CHARS) return false;
  return /^https:\/\/(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?::[0-9]{1,5})?$/.test(origin);
}

/** Whether `url` is one of `origins` followed by nothing or by `/` and a plain path and query. */
export function newChatUrlOk(url: string, origins: readonly string[]): boolean {
  if (url.length > SITE_URL_CHARS) return false;
  return origins.some((o) => {
    if (!siteOriginOk(o) || !url.startsWith(o)) return false;
    const tail = url.slice(o.length);
    return tail === '' || /^\/[A-Za-z0-9\-._~/?=&%]*$/.test(tail);
  });
}

/**
 * The sites to tell the app about: every spec that has a `newChatUrl` that
 * passes the rule. A spec without one (the mock chat), or with one that does
 * not pass, is left out; the app never gets an address this build could not
 * stand behind.
 */
export function siteList(specs: readonly ProviderSpec[]): SiteEntry[] {
  const out: SiteEntry[] = [];
  for (const s of specs) {
    if (s.newChatUrl === undefined || !s.origins.every(siteOriginOk) || !newChatUrlOk(s.newChatUrl, s.origins)) continue;
    out.push({ id: s.id, name: s.name.slice(0, 64), origins: [...s.origins], new_chat_url: s.newChatUrl });
  }
  return out;
}
