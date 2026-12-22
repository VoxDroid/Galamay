// @vitest-environment jsdom
/** "Attach a page" in the side panel, clicked through. */
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import AttachPage from '../../src/ui/components/AttachPage.svelte';
import { PAGE_WORDS } from '../../src/ui/lib/attach-page.ts';
import { fakeBrowser, type FakeOptions } from './page-fake.ts';

let shown: ReturnType<typeof mount> | null = null;

afterEach(() => {
  if (shown) void unmount(shown);
  shown = null;
  document.body.replaceChildren();
});

async function settle(): Promise<void> {
  for (let i = 0; i < 10; i++) {
    await new Promise((r) => setTimeout(r, 0));
    flushSync();
  }
}

async function panel(opts: FakeOptions & { noWay?: boolean; answerSend?: string | null } = {}) {
  const b = fakeBrowser(opts);
  const sent: Array<[string, string]> = [];
  const claims: boolean[] = [];
  shown = mount(AttachPage, {
    target: document.body,
    props: {
      site: 'Chat',
      noWay: opts.noWay ?? false,
      api: b.api,
      claim: (_: string, open: boolean) => claims.push(open),
      send: (name: string, text: string) => {
        sent.push([name, text]);
        return Promise.resolve(opts.answerSend ?? null);
      },
    },
  });
  await settle();
  const q = (id: string): HTMLElement | null => document.querySelector(`[data-testid="${id}"]`);
  const click = async (id: string, index = 0): Promise<void> => {
    (document.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)[index] as HTMLElement).click();
    await settle();
  };
  return { b, sent, claims, q, click, said: (): string => q('attach-said')?.textContent.trim() ?? '' };
}

describe('the button', () => {
  it('lists the tabs with title and address, attaches the chosen one and gives everything back', async () => {
    const p = await panel();
    await p.click('attach-page');
    expect(document.querySelectorAll('[data-testid="attach-tab"]')).toHaveLength(2);
    expect(document.body.textContent).toContain('https://one.example.org/a');
    expect(document.body.textContent).not.toContain('q=1');
    expect((p.q('attach-chosen') as HTMLButtonElement).disabled).toBe(true);
    await p.click('attach-tab', 1);
    await p.click('attach-chosen');
    expect(p.sent.map(([name]) => name)).toEqual(['page-two.example.org.txt']);
    expect(p.sent[0]?.[1]).toContain('text 2');
    expect(p.said()).toBe('Attached page-two.example.org.txt. It goes to Chat when you send your message.');
    expect(p.b.extra()).toEqual([]);
    expect(p.claims.at(-1)).toBe(false);
  });

  it('Cancel gives the list permissions back, and so does closing the panel', async () => {
    const p = await panel();
    await p.click('attach-page');
    await p.click('attach-cancel');
    expect(p.b.extra()).toEqual([]);
    await p.click('attach-page');
    expect(p.b.extra()).toEqual(['scripting', 'tabs']);
    window.dispatchEvent(new Event('pagehide'));
    await settle();
    expect(p.b.extra()).toEqual([]);
  });

  it('says why when refused, when the chat page does not take the file, and on a site with no way', async () => {
    const no = await panel({ answer: () => false });
    await no.click('attach-page');
    expect(no.said()).toBe(PAGE_WORDS.refusedTabs);
    void unmount(shown as object);
    const busy = await panel({ answerSend: 'The AI is writing a reply.' });
    await busy.click('attach-page');
    await busy.click('attach-tab');
    await busy.click('attach-chosen');
    expect(busy.said()).toBe('The AI is writing a reply.');
    void unmount(shown as object);
    const none = await panel({ noWay: true });
    await none.click('attach-page');
    expect(none.said()).toContain('has no way to attach a file');
    expect(none.b.log).toEqual([]);
  });
});
