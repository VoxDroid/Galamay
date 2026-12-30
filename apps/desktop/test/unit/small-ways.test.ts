// Ways through the window that the larger cases leave out: arguments of several lines, a list
// without a task, a browser that is paired and away, and the app's folder on the Browser page.
import { afterEach, describe, expect, it, vi } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import PairingScreen from '../../src/screens/PairingScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import type { AppState } from '../../src/lib/state.svelte.ts';
import type { Snapshot } from '../../src/lib/types.ts';
import { allByTestId, approval, byTestId, chatLabel, click, preview, render, row, scope, settle, snapshot, started, status, todoList, type FakeBackend, type Mounted } from './helpers.ts';

let open: Mounted | null = null;
afterEach(() => {
  open?.destroy();
  open = null;
  document.body.replaceChildren();
  Reflect.deleteProperty(navigator, 'clipboard');
});

async function show(screen: 'home' | 'approvals' | 'browser', snap: Partial<Snapshot>): Promise<{ app: AppState; backend: FakeBackend; target: HTMLElement }> {
  const { app, backend } = await started(snapshot(snap));
  open = screen === 'home' ? render(StatusScreen, { app, go: vi.fn() }) : screen === 'browser' ? render(PairingScreen, { app }) : render(ApprovalsScreen, { app });
  await settle();
  return { app, backend, target: open.target };
}

describe('Small ways', () => {
  it('a server call shows an argument of several lines as those lines, and says when it is cut', async () => {
    const external = { server: 'notes', tool: 'add', arguments: JSON.stringify({ title: 'A', text: 'one\ntwo' }, null, 2), complete: true, read_only: false, destructive: false };
    const call = preview({ tool: 'mcp.notes.add', risk: 'external', effects: [], external });
    const cut = preview({ call_id: 'c2', tool: 'mcp.notes.add', risk: 'external', effects: [], external: { ...external, arguments: '{ "text": "on', complete: false } });
    const { target } = await show('approvals', { approvals: [approval('t0000000000000001', [call, cut])] });
    const shown = allByTestId(target, 'argument').map((a) => a.textContent);
    expect(shown).toHaveLength(2);
    expect(shown[1]).toContain('one\ntwo');
    expect(allByTestId(target, 'external-incomplete')).toHaveLength(1);
  });

  it('a list that names no task stands under the task that goes on', async () => {
    const live = row({ live: true, state: 'running', chat: chatLabel(), tab: 1 });
    const { target } = await show('home', { scopes: [scope()], history: [live], todo_lists: [todoList({ task: null })] } as Partial<Snapshot>);
    expect(target.textContent).toContain('Fix the date column');
  });

  it('the setup page says when the paired browser is away, and copies the code', async () => {
    const away = await show('home', { scopes: [], history: [], status: status({ connected: false }) });
    expect(byTestId(away.target, 'setup-code-step').textContent).toContain('Open that browser to connect.');
    open?.destroy();
    const written = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: written } });
    const { target } = await show('home', { status: status({ connected: false, paired_origin: null, ext_version: null, pairing: { code: '111222', expires_in_ms: 60_000, lifetime_ms: 120_000 } }) });
    click(byTestId(target, 'setup-code-copy'));
    await settle();
    expect(written).toHaveBeenCalledWith('111222');
  });

  it('the Browser page shows the app\u2019s folder, paired or not', async () => {
    for (const paired of [false, true]) {
      const { target, backend } = await show('browser', { extension_folder: '/home/u/data/browser-extension', status: paired ? status() : status({ connected: false, paired_origin: null, ext_version: null }) } as Partial<Snapshot>);
      click(byTestId(target, 'extension-folder-show'));
      await settle();
      expect(backend.openExtensionFolder).toHaveBeenCalled();
      open?.destroy();
    }
  });

  it('a yes to working without asking is taken while the state is not known', async () => {
    const { app, backend } = await show('home', { scopes: [scope()] });
    app.status = null;
    expect((await app.takeOpenDefaults()).ok).toBe(true);
    expect(backend.takeOpenDefaults).toHaveBeenCalled();
  });
});
