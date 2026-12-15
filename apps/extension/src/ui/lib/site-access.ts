/**
 * Which chat sites the browser has not let Galamay use. Only Firefox has any:
 * it treats the sites in `host_permissions` as optional, so a user can leave
 * them out when installing or take them back later. In Chrome the manifest
 * has no host permissions and nothing is ever missing (src/shared/browser.ts).
 */
import type { BrowserApi } from '../../shared/browser.ts';

export interface SiteAccessState {
  /** The sites not allowed now, as match patterns. */
  missing: string[];
  /** What the user's last answer to the browser's question was: none yet, allowed, or refused. */
  answer: 'none' | 'granted' | 'refused';
}

export interface SiteAccessWatch {
  /** Asks the browser for the missing sites. Call it from a click handler, and only from there. */
  allow(): void;
  stop(): void;
}

/** `https://chatgpt.com/*` -> `chatgpt.com`. */
export function siteName(origin: string): string {
  return /^https?:\/\/([^/*]+)/.exec(origin)?.[1] ?? origin;
}

/**
 * Tells `set` which sites are missing now and again whenever that changes
 * (the user can allow or take back a site in the browser's own settings).
 */
export function watchSiteAccess(api: BrowserApi, set: (s: SiteAccessState) => void): SiteAccessWatch {
  let state: SiteAccessState = { missing: [], answer: 'none' };
  let stopped = false;
  const publish = (next: SiteAccessState): void => {
    state = next;
    if (!stopped) set(state);
  };
  const refresh = async (): Promise<void> => {
    const missing = await api.missingHostOrigins();
    publish({ ...state, missing });
  };
  void refresh();
  const unwatch = api.watchHostOrigins(() => void refresh());
  return {
    allow() {
      // The browser only takes the question from inside the click: nothing is awaited before it.
      const asked = state.missing;
      if (asked.length === 0) return;
      void api.requestHostOrigins(asked).then(async (granted) => {
        publish({ ...state, answer: granted ? 'granted' : 'refused' });
        await refresh();
      });
    },
    stop() {
      stopped = true;
      unwatch();
    },
  };
}
