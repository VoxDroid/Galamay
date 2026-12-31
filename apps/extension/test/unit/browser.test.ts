/**
 * The compatibility module (src/shared/browser.ts) with both shapes of the
 * extension API mocked: Chrome's (a side panel, no sidebar, no host
 * permissions) and Firefox's (a sidebar, host permissions the user grants).
 * Nothing here runs in a real Firefox.
 */
import { describe, expect, it, vi } from 'vitest';
import { createBrowserApi, type ExtensionApi } from '../../src/shared/browser.ts';

const SITES = ['https://chatgpt.com/*', 'https://claude.ai/*'];

interface Mocks {
  api: ExtensionApi;
  setOptions: ReturnType<typeof vi.fn>;
  setPanelBehavior: ReturnType<typeof vi.fn>;
  toggle: ReturnType<typeof vi.fn>;
  open: ReturnType<typeof vi.fn>;
  contains: ReturnType<typeof vi.fn>;
  request: ReturnType<typeof vi.fn>;
  clicked: Array<() => void>;
  added: Array<() => void>;
  removed: Array<() => void>;
}

function chromeShape(): Mocks {
  const m = blank('chrome-extension://abcdefghijklmnopabcdefghijklmnop/', []);
  m.api.sidePanel = { setOptions: m.setOptions as never, setPanelBehavior: m.setPanelBehavior as never };
  return m;
}

function firefoxShape(extra: { toggle?: boolean } = {}): Mocks {
  const m = blank('moz-extension://6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90/', SITES);
  m.api.sidebarAction = extra.toggle === false ? { open: m.open as never } : { toggle: m.toggle as never, open: m.open as never };
  m.api.action = { onClicked: { addListener: (l) => void m.clicked.push(l) } };
  m.api.permissions = {
    contains: m.contains as never,
    request: m.request as never,
    onAdded: { addListener: (l) => void m.added.push(l), removeListener: (l) => void m.added.splice(m.added.indexOf(l), 1) },
    onRemoved: { addListener: (l) => void m.removed.push(l), removeListener: (l) => void m.removed.splice(m.removed.indexOf(l), 1) },
  };
  return m;
}

function blank(url: string, hosts: string[]): Mocks {
  const m: Mocks = {
    api: { runtime: { getURL: () => url, getManifest: () => (hosts.length > 0 ? { host_permissions: hosts } : {}) } },
    setOptions: vi.fn(() => Promise.resolve()),
    setPanelBehavior: vi.fn(() => Promise.resolve()),
    toggle: vi.fn(() => Promise.resolve()),
    open: vi.fn(() => Promise.resolve()),
    contains: vi.fn(() => Promise.resolve(true)),
    request: vi.fn(() => Promise.resolve(true)),
    clicked: [],
    added: [],
    removed: [],
  };
  return m;
}

describe('opening the panel from a click on the page', () => {
  it('is Chrome\'s side panel for that tab; nothing without a tab, without the call, or in Firefox', () => {
    const open = vi.fn(() => Promise.reject(new Error('no gesture')));
    const chrome = chromeShape();
    Object.assign(chrome.api.sidePanel as object, { open });
    const api = createBrowserApi({ chrome: chrome.api });
    api.openPanel(4);
    api.openPanel(undefined);
    expect(open.mock.calls).toEqual([[{ tabId: 4 }]]);
    expect(() => createBrowserApi({ chrome: chromeShape().api }).openPanel(4)).not.toThrow();
    const firefox = firefoxShape();
    createBrowserApi({ browser: firefox.api }).openPanel(4);
    expect(firefox.toggle).not.toHaveBeenCalled();
    expect(firefox.open).not.toHaveBeenCalled();
  });

  it('Chrome grants the chat sites at install, so none is ever asked for, though the manifest names them', async () => {
    const chrome = chromeShape();
    Object.assign(chrome.api.runtime as object, { getManifest: () => ({ host_permissions: SITES, side_panel: { default_path: 'x' } }) });
    const api = createBrowserApi({ chrome: chrome.api });
    expect(api.hostOrigins()).toEqual([]);
    await expect(api.missingHostOrigins()).resolves.toEqual([]);
  });
});

describe('which browser', () => {
  it('Chrome has a side panel and no sidebar; Firefox has a sidebar', () => {
    expect(createBrowserApi({ chrome: chromeShape().api }).kind()).toBe('chrome');
    expect(createBrowserApi({ chrome: firefoxShape().api }).kind()).toBe('firefox');
    expect(createBrowserApi({ browser: firefoxShape().api, chrome: firefoxShape().api }).kind()).toBe('firefox');
  });

  it('prefers `browser` where a browser has both', () => {
    const ff = firefoxShape();
    const api = createBrowserApi({ browser: ff.api, chrome: chromeShape().api });
    expect(api.ownOrigin()).toBe('moz-extension://6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90');
  });
});

describe('the extension origin the app sees', () => {
  it('is read from the extension address in both browsers, never built from the add-on id', () => {
    expect(createBrowserApi({ chrome: chromeShape().api }).ownOrigin()).toBe('chrome-extension://abcdefghijklmnopabcdefghijklmnop');
    expect(createBrowserApi({ browser: firefoxShape().api }).ownOrigin()).toBe('moz-extension://6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90');
  });

  it('fails loudly when the address is not one it can read, and where there is no API', () => {
    for (const url of ['', 'about:blank', 'moz-extension://x/some/path', 'moz-extension://x']) {
      expect(() => createBrowserApi({ chrome: blank(url, []).api }).ownOrigin(), url).toThrow();
    }
    expect(() => createBrowserApi({}).ownOrigin()).toThrow();
  });
});

describe('opening the panel from the toolbar button', () => {
  it('Chrome: the panel opens on a click of the button, and a refusal is ignored', () => {
    const m = chromeShape();
    m.setPanelBehavior.mockRejectedValueOnce(new Error('no'));
    createBrowserApi({ chrome: m.api }).openPanelFromToolbar();
    expect(m.setPanelBehavior).toHaveBeenCalledWith({ openPanelOnActionClick: true });
  });

  it('Firefox: a listener on the button toggles the sidebar, and sets up no side panel', () => {
    const m = firefoxShape();
    createBrowserApi({ browser: m.api }).openPanelFromToolbar();
    expect(m.clicked).toHaveLength(1);
    expect(m.setPanelBehavior).not.toHaveBeenCalled();
    m.clicked[0]?.();
    expect(m.toggle).toHaveBeenCalledTimes(1);
    expect(m.open).not.toHaveBeenCalled();
  });

  it('Firefox without toggle opens the sidebar instead; a refusal is ignored', async () => {
    const m = firefoxShape({ toggle: false });
    m.open.mockRejectedValueOnce(new Error('not from a click'));
    createBrowserApi({ browser: m.api }).openPanelFromToolbar();
    m.clicked[0]?.();
    expect(m.open).toHaveBeenCalledTimes(1);
    await Promise.resolve();
  });
});

describe('the panel for a chat tab', () => {
  it('Chrome enables the panel of that tab at its address', () => {
    const m = chromeShape();
    createBrowserApi({ chrome: m.api }).enablePanelFor(7, 'sidepanel/index.html?tab=7');
    expect(m.setOptions).toHaveBeenCalledWith({ tabId: 7, path: 'sidepanel/index.html?tab=7', enabled: true });
  });

  it('Firefox has one sidebar for the window and does nothing', () => {
    const m = firefoxShape();
    createBrowserApi({ browser: m.api }).enablePanelFor(7, 'sidepanel/index.html?tab=7');
    expect(m.setOptions).not.toHaveBeenCalled();
  });
});

describe('site access', () => {
  it('Chrome has no host permissions in its manifest, so nothing is ever missing', async () => {
    const m = chromeShape();
    const api = createBrowserApi({ chrome: m.api });
    expect(api.hostOrigins()).toEqual([]);
    expect(await api.missingHostOrigins()).toEqual([]);
    expect(m.contains).not.toHaveBeenCalled();
  });

  it('Firefox: the sites of the manifest, and of those the ones not allowed', async () => {
    const m = firefoxShape();
    m.contains.mockImplementation((({ origins }: { origins: string[] }) => Promise.resolve(origins[0] === SITES[0])) as (a: unknown) => unknown);
    const api = createBrowserApi({ browser: m.api });
    expect(api.hostOrigins()).toEqual(SITES);
    expect(await api.missingHostOrigins()).toEqual([SITES[1]]);
  });

  it('a site whose state cannot be read counts as missing; patterns that are not sites are left out', async () => {
    const m = firefoxShape();
    m.api.runtime = { getURL: () => 'moz-extension://x/', getManifest: () => ({ host_permissions: [...SITES, '<all_urls>', 'tabs'] }) };
    m.contains.mockRejectedValue(new Error('boom'));
    const api = createBrowserApi({ browser: m.api });
    expect(api.hostOrigins()).toEqual(SITES);
    expect(await api.missingHostOrigins()).toEqual(SITES);
  });

  it('asks the browser in the same turn as the click, before anything is awaited', () => {
    const m = firefoxShape();
    const api = createBrowserApi({ browser: m.api });
    void api.requestHostOrigins(SITES);
    expect(m.request).toHaveBeenCalledTimes(1);
    expect(m.request).toHaveBeenCalledWith({ origins: SITES });
  });

  it('says whether every site was allowed; a refusal and an error are both a no', async () => {
    const m = firefoxShape();
    const api = createBrowserApi({ browser: m.api });
    expect(await api.requestHostOrigins(SITES)).toBe(true);
    m.request.mockResolvedValueOnce(false);
    expect(await api.requestHostOrigins(SITES)).toBe(false);
    m.request.mockRejectedValueOnce(new Error('not from a click'));
    expect(await api.requestHostOrigins(SITES)).toBe(false);
  });

  it('asks nothing for no sites, and is a no where the browser has no permissions API', async () => {
    const m = firefoxShape();
    expect(await createBrowserApi({ browser: m.api }).requestHostOrigins([])).toBe(true);
    expect(m.request).not.toHaveBeenCalled();
    expect(await createBrowserApi({ chrome: chromeShape().api }).requestHostOrigins(SITES)).toBe(false);
  });

  it('tells of a site allowed or taken back, until stopped', () => {
    const m = firefoxShape();
    const api = createBrowserApi({ browser: m.api });
    const changed = vi.fn();
    const stop = api.watchHostOrigins(changed);
    m.added[0]?.();
    m.removed[0]?.();
    expect(changed).toHaveBeenCalledTimes(2);
    stop();
    expect(m.added).toHaveLength(0);
    expect(m.removed).toHaveLength(0);
  });

  it('watching in Chrome, which has no such events, does no harm', () => {
    const stop = createBrowserApi({ chrome: chromeShape().api }).watchHostOrigins(() => undefined);
    expect(() => stop()).not.toThrow();
  });
});
