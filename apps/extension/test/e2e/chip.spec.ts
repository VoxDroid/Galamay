/**
 * The in-page status chip: one word, in a closed shadow root that page
 * scripts cannot open and page styles cannot reach. Read here through the
 * DevTools protocol, which sees closed shadow roots.
 */
import type { CDPSession, Page } from '@playwright/test';
import { test, expect, pair, openChat, openPanel, setMode } from './fixtures.ts';

interface CdpNode {
  nodeId: number;
  nodeType: number;
  nodeName: string;
  nodeValue?: string;
  attributes?: string[];
  children?: CdpNode[];
  shadowRoots?: CdpNode[];
  shadowRootType?: string;
}

interface Chip {
  /** The chip's word. */
  text: string;
  /** Every piece of text inside the closed shadow root. */
  all: string;
  /** The live line after the word, and the slim line under the chip. */
  live: string;
  note: string;
  hostId: number;
  labelId: number;
}

function findChip(node: CdpNode): Chip | null {
  for (const root of node.shadowRoots ?? []) {
    if (root.shadowRootType !== 'closed') continue;
    let label: CdpNode | null = null;
    const texts: string[] = [];
    const byClass: Record<string, string> = {};
    const walk = (n: CdpNode, within: string): void => {
      if (n.nodeType === 3) {
        texts.push(n.nodeValue ?? '');
        byClass[within] = (byClass[within] ?? '') + (n.nodeValue ?? '');
      }
      const attrs = n.attributes ?? [];
      const cls = attrs.indexOf('class');
      const own = cls >= 0 ? (attrs[cls + 1] ?? within) : within;
      if (own === 'chip') label = n;
      for (const c of n.children ?? []) walk(c, own);
    };
    walk(root, '');
    const found = label as CdpNode | null;
    if (found) {
      return { text: byClass['word'] ?? '', all: texts.join(''), live: byClass['live'] ?? '', note: byClass['note'] ?? '', hostId: node.nodeId, labelId: found.nodeId };
    }
  }
  for (const c of node.children ?? []) {
    const r = findChip(c);
    if (r) return r;
  }
  return null;
}

async function withCdp<T>(page: Page, fn: (cdp: CDPSession) => Promise<T>): Promise<T> {
  const cdp = await page.context().newCDPSession(page);
  try {
    return await fn(cdp);
  } finally {
    await cdp.detach();
  }
}

async function readChip(page: Page): Promise<Chip | null> {
  return withCdp(page, async (cdp) => {
    const { root } = (await cdp.send('DOM.getDocument', { depth: -1, pierce: true })) as { root: CdpNode };
    return findChip(root);
  });
}

const chipText = async (page: Page): Promise<string | null> => (await readChip(page))?.text ?? null;

test.describe('status chip', () => {
  test('shows one word that follows the task state', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    await expect.poll(() => chipText(page)).toBe('idle');
    const steps: Array<[string, string]> = [
      ['running', 'working'],
      ['waiting_approval', 'needs approval'],
      ['paused', 'paused'],
      ['running', 'working'],
      ['done', 'idle'],
    ];
    for (const [state, word] of steps) {
      engine.send({ type: 'task_state', tab, task: 'k1', state });
      await expect.poll(() => chipText(page)).toBe(word);
    }
    // After a reload the chip comes back with the current word.
    engine.send({ type: 'task_state', tab, task: 'k1', state: 'paused' });
    await expect.poll(() => chipText(page)).toBe('paused');
    await page.reload();
    await expect.poll(() => chipText(page)).toBe('paused');
  });

  test('a live line while a task is active, on the page and in the side panel; nothing of the computer reaches the page', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const live = async (): Promise<string | null> => (await readChip(page))?.live ?? null;
    const SECRET = 'C:/Users/me/Documents/taxes-2026.pdf';
    engine.send({ type: 'task_state', tab, task: 'a1', state: 'running' });
    await expect.poll(live).toBe('Waiting for the AI');
    await expect(panel.getByTestId('activity-text')).toHaveText('Waiting for the AI');
    engine.send({
      type: 'cards',
      tab,
      task: 'a1',
      cards: [{ id: 'a1:1:c1', call_id: 'c1', tool: 'fs.read', summary: `Read ${SECRET}`, status: 'running', reversible: false, started_at: Date.now() - 5000, progress: { done: 3, total: 10 } }],
    });
    // The page: the tool and the counts, ticking; the panel: the whole summary.
    await expect.poll(live).toMatch(/^Running: fs\.read, 3 of 10, \d+ s$/);
    const first = await live();
    await expect.poll(live, { timeout: 3000 }).not.toBe(first);
    expect((await readChip(page))?.note).toBe('Galamay is still working on this. You can wait, or send a message: the results will follow it.');
    expect((await readChip(page))?.all).not.toContain('taxes');
    await expect(panel.getByTestId('activity-text')).toContainText(`Running: Read ${SECRET}`);
    await expect(panel.getByTestId('activity-note')).toBeVisible();
    // Typing into the chat is never in its way: the chip and the line let clicks through.
    await page.locator('#composer').click();
    await page.keyboard.type('my own words');
    await expect(page.locator('#composer')).toHaveValue('my own words');
    // Results typed but not sent: the words say so, and Send now is offered.
    engine.send({
      type: 'task_state',
      tab,
      task: 'a1',
      state: 'paused',
      reason: 'Galamay could not type its message into the chat (not_sent). Check the chat, then send a message to let the task go on.',
    });
    await expect.poll(live).toBe('Paused: Galamay typed the results but could not send them. They are still in the message box.');
    await expect(panel.getByTestId('send-now')).toBeVisible();
    await expect(panel.getByTestId('continue')).toHaveCount(0);
    // A pause the app explains: its words in the panel, a fixed line on the page, and Continue sends `resume`.
    engine.send({ type: 'task_state', tab, task: 'a1', state: 'paused', reason: `Could not read ${SECRET}.`, activity: { kind: 'paused', text: `Could not read ${SECRET}. Press Continue.` } });
    await expect(panel.getByTestId('activity-text')).toHaveText(`Paused: Could not read ${SECRET}. Press Continue.`);
    await expect.poll(live).toBe('Paused: the Galamay side panel says why.');
    await panel.getByTestId('continue').click();
    await engine.waitFor('resume', (m) => m.task === 'a1');
    engine.send({ type: 'task_state', tab, task: 'a1', state: 'done' });
    await expect.poll(live).toBe('');
    await expect(panel.getByTestId('activity')).toHaveCount(0);
  });

  test('says off while Galamay is switched off, whatever the task does, and follows the task again once on', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    engine.send({ type: 'task_state', tab, task: 'k3', state: 'running' });
    await expect.poll(() => chipText(page)).toBe('working');
    const panel = await openPanel(context, extensionId, tab);
    await setMode(panel, 'off');
    await expect.poll(() => chipText(page)).toBe('off');
    engine.send({ type: 'task_state', tab, task: 'k3', state: 'paused' });
    await page.waitForTimeout(300);
    expect(await chipText(page)).toBe('off');
    await page.reload();
    await expect.poll(() => chipText(page)).toBe('off');
    await setMode(panel, 'every');
    await expect.poll(() => chipText(page)).toBe('paused');
  });

  test('says "not in use" in a chat Galamay is not used in, and follows the task once the chat is chosen', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine, 'ask');
    const { page, tab } = await openChat(context, engine);
    await expect.poll(() => chipText(page)).toBe('not in use');
    engine.send({ type: 'task_state', tab, task: 'k4', state: 'running' });
    await page.waitForTimeout(300);
    expect(await chipText(page)).toBe('not in use');
    const panel = await openPanel(context, extensionId, tab);
    await panel.getByTestId('use-chat').click();
    await expect.poll(() => chipText(page)).toBe('working');
    await panel.getByTestId('stop-chat').click();
    await expect.poll(() => chipText(page)).toBe('not in use');
  });

  test('page scripts cannot open it and no local content reaches the page', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const SECRET = 'SECRET-7Q4 C:/Users/me/Documents/taxes-2026.pdf';
    engine.send({ type: 'task_state', tab, task: 'k2', state: 'waiting_approval' });
    engine.send({ type: 'cards', tab, task: 'k2', cards: [{ id: 'k2:c1', call_id: 'c1', tool: 'fs.read', summary: SECRET, status: 'needs_approval', reversible: false, raw: SECRET }] });
    engine.send({
      type: 'approval',
      tab,
      task: 'k2',
      calls: [{ call_id: 'c1', tool: 'fs.read', summary: SECRET, risk: 'write', reversible: false, reason: SECRET, effects: [{ op: 'read', path: SECRET }] }],
    });
    await expect.poll(() => chipText(page)).toBe('needs approval');

    const probe = await page.evaluate(() => {
      const els = Array.from(document.querySelectorAll('*'));
      return {
        openRoots: els.filter((e) => e.shadowRoot !== null).length,
        hostAttrs: Array.from(document.documentElement.children)
          .filter((e) => e.tagName === 'DIV')
          .map((e) => e.attributes.length),
        hostLight: Array.from(document.documentElement.children)
          .filter((e) => e.tagName === 'DIV')
          .map((e) => e.textContent),
        markup: new XMLSerializer().serializeToString(document),
        text: document.documentElement.innerText,
      };
    });
    expect(probe.openRoots).toBe(0);
    expect(probe.hostAttrs).toEqual([0]);
    expect(probe.hostLight).toEqual(['']);
    expect(probe.markup).not.toContain('SECRET');
    expect(probe.markup).not.toContain('taxes');
    expect(probe.text).not.toContain('SECRET');
    // Inside the closed root there is the word and nothing else.
    expect(await chipText(page)).toBe('needs approval');
  });

  test('says so while the app is away, and idle again when it is back', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page } = await openChat(context, engine);
    await expect.poll(() => chipText(page)).toBe('idle');
    await engine.stop();
    await expect.poll(() => chipText(page), { timeout: 15_000 }).toBe('not connected');
    await engine.start();
    await expect.poll(() => chipText(page), { timeout: 60_000 }).toBe('idle');
  });

  test('hostile page styles cannot hide or restyle it', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page } = await openChat(context, engine);
    await expect.poll(() => chipText(page)).toBe('idle');
    const styleOf = (page: Page): Promise<{ host: Record<string, string>; label: Record<string, string>; width: number; height: number }> =>
      withCdp(page, async (cdp) => {
        const { root } = (await cdp.send('DOM.getDocument', { depth: -1, pierce: true })) as { root: CdpNode };
        const chip = findChip(root);
        if (!chip) throw new Error('no chip');
        await cdp.send('CSS.enable');
        const read = async (nodeId: number): Promise<Record<string, string>> => {
          const { computedStyle } = (await cdp.send('CSS.getComputedStyleForNode', { nodeId })) as {
            computedStyle: Array<{ name: string; value: string }>;
          };
          return Object.fromEntries(computedStyle.map((p) => [p.name, p.value]));
        };
        const { model } = (await cdp.send('DOM.getBoxModel', { nodeId: chip.labelId })) as { model: { width: number; height: number } };
        return { host: await read(chip.hostId), label: await read(chip.labelId), width: model.width, height: model.height };
      });
    const clean = await styleOf(page);

    await page.evaluate(() => {
      const s = document.createElement('style');
      s.textContent = [
        'div, html > div, html > *:last-child { display: none !important; visibility: hidden !important; opacity: 0 !important;',
        '  transform: scale(0) !important; color: rgb(255, 0, 0) !important; font-size: 40px !important;',
        '  --gm-text: rgb(255, 0, 0) !important; --gm-space-5: 2000px !important; --gm-size-xs: 40px !important;',
        '  --gm-status-waiting-bg: rgb(255, 0, 0) !important; --st-bg: rgb(255, 0, 0) !important; }',
        'html { color: rgb(255, 0, 0) !important; font-size: 40px !important; --gm-text: rgb(255, 0, 0) !important; --st-fg: rgb(255, 0, 0) !important; }',
        '* { font-family: serif !important; }',
      ].join('\n');
      document.head.append(s);
    });
    const hostile = await styleOf(page);
    expect(hostile.host['display']).toBe('block');
    expect(hostile.host['visibility']).toBe('visible');
    expect(hostile.host['opacity']).toBe('1');
    expect(hostile.host['transform']).toBe('none');
    for (const prop of ['color', 'font-size', 'font-family', 'right', 'bottom', 'background-color', 'display']) {
      expect(hostile.label[prop], prop).toBe(clean.label[prop]);
    }
    expect(hostile.width).toBeGreaterThan(0);
    expect(hostile.height).toBeGreaterThan(0);
    expect(hostile.label['color']).not.toBe('rgb(255, 0, 0)');
  });

  test('its font loads from the extension, and nothing of the extension is reachable at a fixed address', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page } = await openChat(context, engine);
    await expect.poll(() => chipText(page)).toBe('idle');
    // The chip registers the one exposed font under its own family name, and it loads.
    await expect
      .poll(() => page.evaluate(() => Array.from(document.fonts).filter((f) => f.family.replace(/"/g, '') === 'Galamay Chip Text').map((f) => f.status)))
      .toEqual(['loaded']);
    // The word is drawn with it.
    const used = await withCdp(page, async (cdp) => {
      const { root } = (await cdp.send('DOM.getDocument', { depth: -1, pierce: true })) as { root: CdpNode };
      let word: number | null = null;
      const walk = (n: CdpNode): void => {
        const a = n.attributes ?? [];
        if (a[a.indexOf('class') + 1] === 'word' && a.includes('class')) word = n.nodeId;
        for (const c of [...(n.children ?? []), ...(n.shadowRoots ?? [])]) walk(c);
      };
      walk(root);
      const found = word as number | null;
      if (found === null) throw new Error('no word');
      await cdp.send('CSS.enable');
      const { fonts } = (await cdp.send('CSS.getPlatformFontsForNode', { nodeId: found })) as { fonts: Array<{ familyName: string }> };
      return fonts.map((f) => f.familyName);
    });
    expect(used).toEqual(['Atkinson Hyperlegible Next']);
    // The page cannot fetch the font, or anything else, at the extension's fixed address.
    const reached = await page.evaluate(async (id) => {
      const out: Record<string, string | number> = {};
      for (const p of ['fonts/atkinson-hyperlegible-next/AtkinsonHyperlegibleNext-VF.woff2', 'fonts/fraunces/Fraunces-VF.woff2', 'manifest.json', 'icons/galamay-32.png']) {
        try {
          out[p] = (await fetch(`chrome-extension://${id}/${p}`)).status;
        } catch {
          out[p] = 'blocked';
        }
      }
      return out;
    }, extensionId);
    expect(Object.values(reached)).toEqual(['blocked', 'blocked', 'blocked', 'blocked']);
  });

  test('a page that removes the chip gets it back', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page } = await openChat(context, engine);
    await expect.poll(() => chipText(page)).toBe('idle');
    await page.evaluate(() => {
      for (const e of Array.from(document.documentElement.children)) if (e.tagName === 'DIV') e.remove();
    });
    await expect.poll(() => chipText(page)).toBe('idle');
  });
});
