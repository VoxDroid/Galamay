// @vitest-environment jsdom
/** The notice of a waiting page file, and what each side tells the background again when it comes back. */
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { greet } from '../../src/content/greet.ts';
import type { ContentToBg, PanelToBg } from '../../src/shared/internal.ts';
import PageFileNotice from '../../src/ui/components/PageFileNotice.svelte';
import { claimsAgain } from '../../src/ui/lib/attach-page.ts';
import { connectBackground } from '../../src/ui/lib/background.ts';

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

describe('the notice in the side panel', () => {
  it('says that nothing is sent, and "The file is gone" says so to the background', () => {
    let gone = 0;
    const shown = mount(PageFileNotice, {
      target: document.body,
      props: {
        gone: () => {
          gone++;
        },
      },
    });
    flushSync();
    expect(document.querySelector('[data-testid="page-file"]')?.textContent).toContain('Galamay sends nothing on this page');
    document.querySelector<HTMLElement>('[data-testid="page-file-gone"]')?.click();
    expect(gone).toBe(1);
    void unmount(shown);
  });
});

describe('a background that started again', () => {
  it('is told what the panel still has open', async () => {
    vi.useFakeTimers();
    const connections: Array<{ posted: PanelToBg[]; drop: () => void }> = [];
    vi.stubGlobal('chrome', {
      runtime: {
        connect: () => {
          const posted: PanelToBg[] = [];
          let drop = (): void => undefined;
          connections.push({ posted, drop: () => drop() });
          return {
            postMessage: (m: PanelToBg) => posted.push(m),
            onMessage: { addListener: () => undefined },
            onDisconnect: { addListener: (f: () => void) => (drop = f) },
            disconnect: () => undefined,
          };
        },
      },
    });
    const claimed = new Set<string>();
    const link = connectBackground(
      () => undefined,
      undefined,
      () => claimsAgain(claimed),
    );
    claimed.add('one');
    connections[0]?.drop();
    await vi.advanceTimersByTimeAsync(1000);
    expect(connections[1]?.posted).toEqual([{ k: 'subscribe' }, { k: 'page_access', id: 'one', open: true }]);
    link.close();
  });

  it('is told again by the page that a file waits', () => {
    const hello = { k: 'hello' } as ContentToBg;
    const posted: ContentToBg[] = [];
    const port = { postMessage: (m: ContentToBg) => posted.push(m) };
    greet(port, hello, false);
    expect(posted).toEqual([hello]);
    posted.length = 0;
    greet(port, hello, true);
    expect(posted).toEqual([hello, { k: 'page_file', waiting: true }]);
  });
});
