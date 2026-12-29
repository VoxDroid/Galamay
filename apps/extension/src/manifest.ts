/**
 * Builds manifest.json. Host access comes only from the providers of the
 * build, so the build asks for access to those chat sites and no other; a
 * build without providers asks for none. The content scripts run on their
 * match patterns, and `host_permissions` names the same patterns: the side
 * panel needs the address of a tab on one of those sites to say that a page
 * opened before Galamay was installed must be reloaded. It adds no warning at
 * install, and the CSP below still lets the extension's own pages and worker
 * reach nothing but the local link.
 * Web accessible resources likewise exist only when there are providers:
 * PAGE_RESOURCES (the chip's font file and the two sizes of the Galamay
 * mark), for the provider origins only.
 *
 * Optional permissions, none demanded at install, are for "Attach a page":
 * the list of tabs, the reader, and the sites of the tabs the user chooses.
 * Each is asked for at the user's click and given back after
 * (src/ui/lib/attach-page.ts).
 */
import { LINK_PORTS } from './shared/protocol.ts';
import { PAGE_RESOURCES, iconPath } from './shared/assets.ts';
import { TAB_PERMISSIONS } from './shared/attach-page.ts';
import type { ProviderSpec } from './providers/spec.ts';

export const PATHS = Object.freeze({
  background: 'background.js',
  content: 'content.js',
  /** The script for the page's own world, on the sites that need it (src/page/code.ts). */
  pageCode: 'page-code.js',
  sidePanel: 'sidepanel/index.html',
  pairing: 'pair/index.html',
});

export function extensionPagesCsp(): string {
  const connect = LINK_PORTS.map((p) => `ws://127.0.0.1:${p}`).join(' ');
  return [
    "default-src 'none'",
    "script-src 'self'",
    "style-src 'self'",
    "img-src 'self'",
    "font-src 'self'",
    `connect-src ${connect}`,
    "object-src 'none'",
    "base-uri 'none'",
    "form-action 'none'",
    "frame-ancestors 'none'",
    // Svelte creates its static templates through this one policy; any other
    // HTML sink with a plain string throws.
    "require-trusted-types-for 'script'",
    'trusted-types svelte-trusted-html',
  ].join('; ');
}

/** The sites the user may be asked for, one origin at a time, by "Attach a page". */
export const PAGE_HOSTS = ['http://*/*', 'https://*/*'] as const;

export function buildManifest(providers: readonly ProviderSpec[], version: string): Record<string, unknown> {
  const matches = [...new Set(providers.flatMap((p) => p.matches))];
  for (const m of matches) {
    if (m === '<all_urls>' || m.includes('://*/') || m.startsWith('*://*')) {
      throw new Error(`refusing a broad match pattern: ${m}`);
    }
  }
  const icons = { '16': iconPath(16), '32': iconPath(32), '48': iconPath(48), '128': iconPath(128) };
  const manifest: Record<string, unknown> = {
    manifest_version: 3,
    name: 'Galamay',
    description: 'Turns web AI chats like ChatGPT and Gemini into agents on your computer, together with the Galamay app.',
    version,
    minimum_chrome_version: '116',
    icons,
    action: { default_title: 'Galamay', default_icon: { '16': iconPath(16), '32': iconPath(32) } },
    background: { service_worker: PATHS.background, type: 'module' },
    side_panel: { default_path: PATHS.sidePanel },
    options_ui: { page: PATHS.pairing, open_in_tab: true },
    permissions: ['storage', 'sidePanel', 'alarms'],
    optional_permissions: [...TAB_PERMISSIONS],
    // Any web page can be one the user chooses; only its own origin is asked for.
    optional_host_permissions: [...PAGE_HOSTS],
    content_security_policy: { extension_pages: extensionPagesCsp() },
    // No web page and no other extension may message this extension. The list
    // is empty on purpose. The browser's extensions page shows a line under
    // "Errors" for it ("specifies neither 'matches' nor 'ids'; nothing will be
    // able to connect"): that is a notice, not a fault, and it is what we want.
    externally_connectable: { ids: [] },
  };
  if (matches.length > 0) {
    manifest['host_permissions'] = matches;
    manifest['content_scripts'] = [
      { matches, js: [PATHS.content], run_at: 'document_start', all_frames: false },
    ];
    const inPage = [...new Set(providers.filter((p) => p.codeBlock?.redrawn?.fromPage === true).flatMap((p) => p.matches))];
    if (inPage.length > 0) {
      (manifest['content_scripts'] as unknown[]).push({ matches: inPage, js: [PATHS.pageCode], run_at: 'document_start', all_frames: false, world: 'MAIN' });
    }
    // The chip's font, and nothing else, for the provider origins only. A
    // dynamic URL changes every browser session, so a page cannot use a
    // fixed address to find out that Galamay is installed.
    manifest['web_accessible_resources'] = [
      { resources: [...PAGE_RESOURCES], matches: warMatches(matches), use_dynamic_url: true },
    ];
  }
  return manifest;
}

/** `https://host/*` for each content script pattern: resources are matched by origin only. */
export function warMatches(matches: readonly string[]): string[] {
  const out = new Set<string>();
  for (const m of matches) {
    const at = /^(https?:\/\/[^/*]+)\//.exec(m);
    if (!at?.[1]) throw new Error(`cannot derive an origin from ${m}`);
    out.add(`${at[1]}/*`);
  }
  return [...out];
}

/**
 * The add-on id in the Firefox manifest. It never changes: Firefox matches
 * updates and the extension's own data (its storage, its pairing) by it, so
 * another id is another add-on. `GALAMAY_FIREFOX_ID` sets another one at
 * build time, for a copy someone publishes as their own.
 */
export const FIREFOX_ID = 'galamay@voxdroid';

/**
 * Firefox 128 (the extended support release of 2024) is the oldest version
 * the build is written for. What it uses: a Manifest V3 event page that is a
 * module (112); `storage.session` (115); the sites in `host_permissions` are
 * shown, and can be allowed, when the add-on is installed (127);
 * constructable style sheets in a shadow root (101); `sidebarAction.toggle`
 * (109). Nothing needs more.
 */
export const FIREFOX_MIN_VERSION = '128.0';

/**
 * The Firefox (Manifest V3) manifest, made from the Chrome one so the two
 * cannot drift apart. What differs, and why:
 * - `browser_specific_settings.gecko`: the add-on id and the oldest Firefox,
 *   and the statement that Galamay collects no data (nothing leaves the
 *   computer; the link goes to 127.0.0.1 only).
 * - `background.scripts` (an event page) in place of `service_worker`.
 * - `sidebar_action` (the side panel page, once per window) in place of
 *   `side_panel`, and no `sidePanel` permission.
 * - `host_permissions` are optional and user-granted in Firefox, and the side
 *   panel asks for them.
 * - No `externally_connectable` (Firefox has no such key): no web page can
 *   message a Firefox extension, and the background has no listener for
 *   messages or connections from other extensions (a test checks both the
 *   source and the build).
 * - No `minimum_chrome_version`, and no `use_dynamic_url` on the web
 *   accessible resources: Firefox's `moz-extension://` address already holds
 *   an id made for each install that a page cannot learn.
 * The CSP is the same.
 */
export function buildFirefoxManifest(
  providers: readonly ProviderSpec[],
  version: string,
  id: string = FIREFOX_ID,
): Record<string, unknown> {
  // An id Firefox accepts: an address, or a GUID in braces.
  if (!/^[^@\s{}]+@[^@\s{}]+$/.test(id) && !/^\{[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\}$/i.test(id)) {
    throw new Error(`not a Firefox add-on id: ${id}`);
  }
  const m = buildManifest(providers, version);
  const matches = [...new Set(providers.flatMap((p) => p.matches))];
  delete m['minimum_chrome_version'];
  delete m['externally_connectable'];
  delete m['side_panel'];
  m['browser_specific_settings'] = {
    gecko: { id, strict_min_version: FIREFOX_MIN_VERSION, data_collection_permissions: { required: ['none'] } },
  };
  m['background'] = { scripts: [PATHS.background], type: 'module' };
  m['sidebar_action'] = {
    default_title: 'Galamay',
    default_panel: PATHS.sidePanel,
    default_icon: { '16': iconPath(16), '32': iconPath(32) },
    open_at_install: true,
  };
  m['permissions'] = ['storage', 'alarms'];
  if (matches.length > 0) {
    m['web_accessible_resources'] = [{ resources: [...PAGE_RESOURCES], matches: warMatches(matches) }];
  }
  return m;
}
