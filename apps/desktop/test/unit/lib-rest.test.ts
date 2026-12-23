// The words for a chat that is hardly known, and what the
// app's state keeps when the engine cannot be asked.
import { describe, expect, it, vi } from 'vitest';
import { chatWords, sitesIn } from '../../src/lib/chat.ts';
import { LANGUAGES } from '../../src/generated/i18n/languages.ts';
import { loadLanguage } from '../../src/generated/i18n/load.ts';
import { startLanguage } from '../../src/lib/language.ts';
import { seen } from '../../src/lib/seen.ts';
import { snapshot, row, started } from './helpers.ts';

const refused = { code: 'engine_down', message: 'Galamay is not running.' };

describe('The words for a chat that carries no site and no title', () => {
  it('use its id and tab, or say that it was not recorded', () => {
    expect(chatWords(null, null, '').text).toBe('Chat not recorded');
    expect(chatWords(null, 4, '').text).toBe('tab 4');
    expect(chatWords(null, 4, 'abc').text).toBe('abc, tab 4');
    expect(chatWords({ chat: 'abc' }, null).text).toBe('abc');
    expect(chatWords({ chat: 'abc', title: 'A title alone' })).toMatchObject({ site: null, text: 'A title alone' });
  });

  it('name a site by its id when it has no name of its own, rows without a site last', () => {
    const list = sitesIn([row({ chat: null }), row({ chat: { chat: 'a', site: 'zed' } }), row({ chat: { chat: 'b', site: 'alpha', site_name: 'Alpha' } }), row({ chat: null })]);
    expect(list.map((s) => [s.name, s.count])).toEqual([
      ['Alpha', 1],
      ['zed', 1],
      ['Site not recorded', 2],
    ]);
    const other = sitesIn([row({ chat: { chat: 'b', site: 'alpha' } }), row({ chat: null }), row({ chat: { chat: 'a', site: 'beta' } })]);
    expect(other.map((s) => s.name)).toEqual(['alpha', 'beta', 'Site not recorded']);
  });
});

describe('What is asked of an engine that does not answer', () => {
  it('leaves a notice when the window cannot be moved, and does not call it filled', async () => {
    const { app, backend } = await started();
    backend.windowControl.mockRejectedValueOnce(refused);
    expect(await app.windowControl('maximize')).toBe(false);
    expect(app.notices.map((n) => n.text)).toContain(refused.message);
  });

  it('does not know how many calls a mode would run', async () => {
    const { app, backend } = await started();
    backend.modeWouldRun.mockRejectedValueOnce(refused);
    expect(await app.modeWouldRun('auto')).toBeNull();
  });

  it('says why the tool servers could not be read, with no list from before', async () => {
    const { app, backend } = await started();
    backend.mcpServers.mockRejectedValueOnce(refused);
    await app.loadServers();
    expect([app.serversError, app.servers]).toEqual([refused.message, []]);
    await app.loadServers();
    expect(app.serversError).toBeNull();
    backend.mcpServers.mockRejectedValueOnce(refused);
    await app.loadServers();
    expect(app.serversError).toBe(refused.message);
  });

  it('shows no site rather than none read yet, and keeps what was read before', async () => {
    const { app, backend } = await started();
    backend.sitesOverview.mockRejectedValueOnce(refused);
    await app.loadSites();
    expect(app.sites).toEqual({ sites: [], chats: [], probes: [] });
    backend.sitesOverview.mockResolvedValueOnce({ sites: [{ id: 'grok', name: 'Grok' }], chats: [], probes: [] });
    await app.loadSites();
    backend.sitesOverview.mockRejectedValueOnce(refused);
    await app.loadSites();
    expect(app.sites?.sites).toHaveLength(1);
  });

  it('takes a picture of the app without the optional tools as having none known', async () => {
    const bare = snapshot();
    delete (bare as { extra_tools?: unknown }).extra_tools;
    const { app } = await started(bare);
    expect(app.extraTools).toBeNull();
  });
});

describe('Every language that is offered', () => {
  it('has its texts, which the window reads and passes to the tray', async () => {
    for (const { code } of LANGUAGES) {
      if (code === 'en') continue;
      const useLanguage = vi.fn<(code: string, words: unknown) => Promise<void>>(() => Promise.resolve());
      expect(await startLanguage({ language: () => Promise.resolve(code), useLanguage }, [])).toBe(code);
      expect(document.documentElement.lang).toBe(code);
      expect(useLanguage.mock.calls[0]?.[1]).not.toBeNull();
    }
    await loadLanguage('en', () => Promise.reject(new Error('not read for English')));
  });
});

describe('Whether the end of a list was on screen', () => {
  it('counts only once it really shows, and as seen where that cannot be told', () => {
    let tell: (entries: { isIntersecting: boolean }[]) => void = () => undefined;
    const disconnect = vi.fn();
    vi.stubGlobal(
      'IntersectionObserver',
      class {
        constructor(cb: typeof tell) {
          tell = cb;
        }
        observe = vi.fn();
        disconnect = disconnect;
      },
    );
    const onSeen = vi.fn();
    const watched = seen(document.body, onSeen);
    tell([{ isIntersecting: false }]);
    expect(onSeen).not.toHaveBeenCalled();
    tell([{ isIntersecting: true }]);
    expect(onSeen).toHaveBeenCalledTimes(1);
    watched.destroy();
    expect(disconnect).toHaveBeenCalledTimes(2);
    vi.stubGlobal('IntersectionObserver', undefined);
    seen(document.body, onSeen).destroy();
    expect(onSeen).toHaveBeenCalledTimes(2);
    vi.unstubAllGlobals();
  });
});
