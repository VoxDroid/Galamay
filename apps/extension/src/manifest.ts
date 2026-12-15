/**
 * Builds manifest.json. Content scripts (the only host access the extension
 * has) come only from the providers of the build, so the build asks for
 * access to those chat sites and no other; a build without providers asks
 * for no host access at all. No host_permissions: content script match
 * patterns are enough to inject, and nothing else needs access to a site.
 * Web accessible resources likewise exist only when there are providers:
 * PAGE_RESOURCES (the chip's font file and the two sizes of the Galamay
 * mark), for the provider origins only.
 */
import { LINK_PORTS } from './shared/protocol.ts';
import { PAGE_RESOURCES, iconPath } from './shared/assets.ts';
import type { ProviderSpec } from './providers/spec.ts';

export const PATHS = Object.freeze({
  background: 'background.js',
  content: 'content.js',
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
    description: 'Lets the AI chat you already use work with files on this computer, through the Galamay app.',
    version,
    minimum_chrome_version: '116',
    icons,
    action: { default_title: 'Galamay', default_icon: { '16': iconPath(16), '32': iconPath(32) } },
    background: { service_worker: PATHS.background, type: 'module' },
    side_panel: { default_path: PATHS.sidePanel },
    options_ui: { page: PATHS.pairing, open_in_tab: true },
    permissions: ['storage', 'sidePanel', 'alarms'],
    content_security_policy: { extension_pages: extensionPagesCsp() },
    // No web page and no other extension may message this extension. The list
    // is empty on purpose. The browser's extensions page shows a line under
    // "Errors" for it ("specifies neither 'matches' nor 'ids'; nothing will be
    // able to connect"): that is a notice, not a fault, and it is what we want.
    externally_connectable: { ids: [] },
  };
  if (matches.length > 0) {
    manifest['content_scripts'] = [
      { matches, js: [PATHS.content], run_at: 'document_start', all_frames: false },
    ];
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
