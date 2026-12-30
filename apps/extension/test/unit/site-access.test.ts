// @vitest-environment jsdom
/**
 * The side panel's note about chat sites the browser has not allowed
 * (Firefox only): what it says, that it asks only from a click, and that it
 * shows nothing where nothing is missing.
 */
import { describe, expect, it, vi } from 'vitest';
import { render } from './render-body.ts';
import SiteAccess from '../../src/ui/components/SiteAccess.svelte';
import { siteName, watchSiteAccess, type SiteAccessState } from '../../src/ui/lib/site-access.ts';
import type { BrowserApi } from '../../src/shared/browser.ts';

const SITES = ['https://chatgpt.com/*', 'https://claude.ai/*'];

function fake(over: Partial<BrowserApi> = {}): { api: BrowserApi; changed: Array<() => void> } {
  const changed: Array<() => void> = [];
  const api: BrowserApi = {
    kind: () => 'firefox',
    ownOrigin: () => 'moz-extension://x',
    openPanelFromToolbar: () => undefined,
    openPanel: () => undefined,
    enablePanelFor: () => undefined,
    hostOrigins: () => SITES,
    missingHostOrigins: () => Promise.resolve(SITES),
    requestHostOrigins: () => Promise.resolve(true),
    watchHostOrigins: (l) => {
      changed.push(l);
      return () => void changed.splice(changed.indexOf(l), 1);
    },
    ...over,
  };
  return { api, changed };
}

const settle = async (): Promise<void> => {
  for (let i = 0; i < 5; i++) await Promise.resolve();
};

describe('the note in the side panel', () => {
  it('names the sites that are missing and offers one button', () => {
    const html = render(SiteAccess, { props: { initial: { missing: SITES, answer: 'none' } } }).body;
    expect(html).toContain('data-testid="site-access"');
    expect(html).toContain('Galamay is not allowed on the chat sites yet.');
    expect(html).toContain('chatgpt.com, claude.ai');
    expect(html).toContain('data-testid="site-access-allow"');
    expect(html).not.toContain('site-access-refused');
  });

  it('after a refusal says so and where else to allow them', () => {
    const html = render(SiteAccess, { props: { initial: { missing: SITES, answer: 'refused' } } }).body;
    expect(html).toContain('data-testid="site-access-refused"');
    expect(html).toContain('Permissions');
  });

  it('after the sites were allowed says to reload the chat page', () => {
    const html = render(SiteAccess, { props: { initial: { missing: [], answer: 'granted' } } }).body;
    expect(html).toContain('data-testid="site-access-granted"');
    expect(html).toContain('Reload the chat page');
  });

  it('shows nothing where nothing is missing (always so in Chrome)', () => {
    const html = render(SiteAccess, { props: { initial: { missing: [], answer: 'none' } } }).body;
    expect(html).not.toContain('site-access');
  });
});

describe('watching the access', () => {
  it('gives the host name of a pattern', () => {
    expect(siteName('https://chat.deepseek.com/*')).toBe('chat.deepseek.com');
    expect(siteName('odd')).toBe('odd');
  });

  it('tells which sites are missing at the start and again when the browser says it changed', async () => {
    let missing = SITES;
    const { api, changed } = fake({ missingHostOrigins: () => Promise.resolve(missing) });
    const seen: SiteAccessState[] = [];
    watchSiteAccess(api, (s) => seen.push(s));
    await settle();
    expect(seen.at(-1)).toEqual({ missing: SITES, answer: 'none' });
    missing = [];
    changed[0]?.();
    await settle();
    expect(seen.at(-1)).toEqual({ missing: [], answer: 'none' });
  });

  it('allow asks for exactly the missing sites, in the click, and reads the state again after', async () => {
    let missing = SITES;
    const request = vi.fn(() => {
      missing = [];
      return Promise.resolve(true);
    });
    const { api } = fake({ missingHostOrigins: () => Promise.resolve(missing), requestHostOrigins: request });
    const seen: SiteAccessState[] = [];
    const w = watchSiteAccess(api, (s) => seen.push(s));
    await settle();
    w.allow();
    expect(request).toHaveBeenCalledTimes(1);
    expect(request).toHaveBeenCalledWith(SITES);
    await settle();
    expect(seen.at(-1)).toEqual({ missing: [], answer: 'granted' });
  });

  it('a refusal keeps the sites listed and says refused', async () => {
    const { api } = fake({ requestHostOrigins: () => Promise.resolve(false) });
    const seen: SiteAccessState[] = [];
    const w = watchSiteAccess(api, (s) => seen.push(s));
    await settle();
    w.allow();
    await settle();
    expect(seen.at(-1)).toEqual({ missing: SITES, answer: 'refused' });
  });

  it('asks for nothing when nothing is missing, and says nothing after it was stopped', async () => {
    const request = vi.fn(() => Promise.resolve(true));
    const { api, changed } = fake({ missingHostOrigins: () => Promise.resolve([]), requestHostOrigins: request });
    const seen: SiteAccessState[] = [];
    const w = watchSiteAccess(api, (s) => seen.push(s));
    await settle();
    w.allow();
    expect(request).not.toHaveBeenCalled();
    w.stop();
    expect(changed).toHaveLength(0);
    const before = seen.length;
    await settle();
    expect(seen).toHaveLength(before);
  });
});
