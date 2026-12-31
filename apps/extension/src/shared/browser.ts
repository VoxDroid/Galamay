/**
 * The places where Chrome (and Edge) and Firefox differ for this extension,
 * in one small module. Everything else in the extension calls the `chrome.*`
 * namespace, which both browsers have in Manifest V3 and which returns
 * promises in both; only what is listed here is different:
 *
 * - The side panel. Chrome has a panel per tab (`chrome.sidePanel`), opened
 *   by the toolbar button. Firefox has one sidebar per window
 *   (`sidebarAction`, declared as `sidebar_action` in the manifest) that
 *   follows the active tab, and opens it from the toolbar button only
 *   through an `action.onClicked` listener.
 * - The extension's origin. The app sees it as the `Origin` of the link and
 *   pairs with it. Chrome's is `chrome-extension://<id>`; Firefox's is
 *   `moz-extension://<uuid>`, where the uuid is made for each install and is
 *   not `runtime.id` (that is the add-on id). So the origin is read from
 *   the extension's own address, never built from the id.
 * - Opening the side panel from a click on the page. Chrome can
 *   (`sidePanel.open`, with the click); Firefox opens its sidebar only from
 *   its own button.
 * - Site access. In Firefox the sites in `host_permissions` are optional:
 *   the user can leave them out or take them back, and the content script
 *   does not run on a site that is not allowed. The side panel shows what
 *   is missing and asks for it from a click (`permissions.request` needs
 *   one). Chrome grants them with the install (the same sites the content
 *   script runs on), so nothing is ever missing.
 *
 * The functions look the browser up each time they are called, so the module
 * can be loaded anywhere (a test, a page without `chrome`) and is checked
 * with both shapes of the API mocked.
 */

/** The part of an extension API object this module uses (`chrome` or `browser`). */
export interface ExtensionApi {
  runtime?: {
    getURL(path: string): string;
    getManifest(): { host_permissions?: string[] | undefined; side_panel?: unknown };
  };
  sidePanel?: {
    setOptions(options: { tabId: number; path: string; enabled: boolean }): Promise<unknown>;
    setPanelBehavior(behavior: { openPanelOnActionClick: boolean }): Promise<unknown>;
    open?(options: { tabId: number }): Promise<unknown>;
  };
  sidebarAction?: {
    toggle?(): Promise<unknown>;
    open?(): Promise<unknown>;
  };
  action?: {
    onClicked: { addListener(listener: () => void): void };
  };
  permissions?: {
    contains(permissions: { origins: string[] }): Promise<boolean>;
    request(permissions: { origins: string[] }): Promise<boolean>;
    onAdded?: { addListener(listener: () => void): void; removeListener(listener: () => void): void };
    onRemoved?: { addListener(listener: () => void): void; removeListener(listener: () => void): void };
  };
}

/** What the module looks at: `browser` (Firefox) is preferred over `chrome` where both exist. */
export interface ExtensionGlobals {
  chrome?: ExtensionApi | undefined;
  browser?: ExtensionApi | undefined;
}

export type BrowserKind = 'chrome' | 'firefox';

export interface BrowserApi {
  /** Firefox when the browser has a sidebar action, Chrome (and Edge) otherwise. */
  kind(): BrowserKind;
  /** `chrome-extension://<id>` or `moz-extension://<uuid>`: the `Origin` the app sees (docs/protocol.md section 2). */
  ownOrigin(): string;
  /** Background, once at start: the toolbar button opens the side panel (Chrome) or the sidebar (Firefox). */
  openPanelFromToolbar(): void;
  /** Background: the side panel may be opened for this chat tab, with its address. Firefox has one sidebar, so nothing to do. */
  enablePanelFor(tab: number, path: string): void;
  /**
   * Background, at once from the message of a click in the tab: opens its side
   * panel. Firefox opens its sidebar only from its own button, so nothing to do.
   */
  openPanel(tab: number | undefined): void;
  /**
   * The sites the user may have to allow: none in Chrome, where they are given
   * with the install; the chat sites in Firefox, where they are optional.
   */
  hostOrigins(): string[];
  /** Of those, the ones the user has not allowed (or took back). */
  missingHostOrigins(): Promise<string[]>;
  /**
   * Asks the user for these sites. Must be called from the click handler,
   * before any `await`: Firefox refuses the request otherwise. True only when
   * every site was allowed.
   */
  requestHostOrigins(origins: readonly string[]): Promise<boolean>;
  /** Calls `onChange` when the user allows or takes back a site, in the browser's own settings too. Returns the way to stop. */
  watchHostOrigins(onChange: () => void): () => void;
}

const noop = (): void => undefined;

/** The browser's API object for this call, or undefined where there is none. */
function pick(g: ExtensionGlobals): ExtensionApi | undefined {
  return g.browser ?? g.chrome;
}

export function createBrowserApi(g: ExtensionGlobals = globalThis as ExtensionGlobals): BrowserApi {
  const kind = (): BrowserKind => (pick(g)?.sidebarAction !== undefined ? 'firefox' : 'chrome');
  const ext = (): ExtensionApi => {
    const e = pick(g);
    if (e === undefined) throw new Error('no extension API here');
    return e;
  };
  const hostOrigins = (): string[] => {
    try {
      const manifest = ext().runtime?.getManifest();
      // Chrome's manifest names them too (the panel reads a chat tab's address), but grants them at install.
      if (manifest?.side_panel !== undefined) return [];
      return (manifest?.host_permissions ?? []).filter((o) => /^https?:\/\//.test(o));
    } catch {
      return [];
    }
  };
  return {
    kind,
    ownOrigin() {
      const url = ext().runtime?.getURL('') ?? '';
      const m = /^([a-z][a-z-]*:\/\/[^/]+)\/$/.exec(url);
      if (!m?.[1]) throw new Error(`cannot read the extension's origin from ${url}`);
      return m[1];
    },
    openPanelFromToolbar() {
      const e = ext();
      if (kind() === 'firefox') {
        // `toggle` where the browser has it; `open` before. Both work from the click only.
        e.action?.onClicked.addListener(() => {
          const s = e.sidebarAction;
          const opened = s?.toggle ? s.toggle() : s?.open?.();
          void Promise.resolve(opened).catch(noop);
        });
        return;
      }
      void e.sidePanel?.setPanelBehavior({ openPanelOnActionClick: true }).catch(noop);
    },
    enablePanelFor(tab, path) {
      const e = ext();
      if (kind() === 'firefox') return;
      void e.sidePanel?.setOptions({ tabId: tab, path, enabled: true }).catch(noop);
    },
    openPanel(tab) {
      const e = ext();
      if (tab === undefined || kind() === 'firefox') return;
      void e.sidePanel?.open?.({ tabId: tab }).catch(noop);
    },
    hostOrigins,
    async missingHostOrigins() {
      const permissions = pick(g)?.permissions;
      const missing: string[] = [];
      for (const origin of hostOrigins()) {
        try {
          if ((await permissions?.contains({ origins: [origin] })) === true) continue;
        } catch {
          // A site whose state cannot be read counts as missing.
        }
        missing.push(origin);
      }
      return missing;
    },
    requestHostOrigins(origins) {
      const permissions = pick(g)?.permissions;
      if (!permissions || origins.length === 0) return Promise.resolve(origins.length === 0);
      // No await before this call: it has to run inside the click.
      return permissions.request({ origins: [...origins] }).then(
        (granted) => granted,
        () => false,
      );
    },
    watchHostOrigins(onChange) {
      const permissions = pick(g)?.permissions;
      permissions?.onAdded?.addListener(onChange);
      permissions?.onRemoved?.addListener(onChange);
      return () => {
        permissions?.onAdded?.removeListener(onChange);
        permissions?.onRemoved?.removeListener(onChange);
      };
    },
  };
}

/** The browser this code runs in. */
export const browserApi: BrowserApi = createBrowserApi();
