// Home: the work in the middle, a chat one click away, the last work undone from where it ended.
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import type { AppState, Screen } from '../../src/lib/state.svelte.ts';
import type { SitesView, Snapshot } from '../../src/lib/types.ts';
import { programWords } from '../../src/lib/programs.ts';
import {
  allByTestId, approval, buttonByText, byTestId, chatLabel, click, pairingDetails, preview, proc, render, row, scope, settle, snapshot, started, status, todoList,
  type FakeBackend, type Mounted,
} from './helpers.ts';

const T = 't0000000000000001';
const live = (over = {}) => row({ task: T, live: true, state: 'running', chat: chatLabel(), tab: 1, ...over });
const site = (id: string, name: string) => ({ id, name, url: `https://${id}.example/` }) as SitesView['sites'][number];
const SITES: SitesView = { sites: ['one', 'two', 'three', 'four', 'grok'].map((s) => site(s, s.toUpperCase())), chats: [], probes: [] };
const refused = { code: 'failed', message: 'It could not be done.' };

let open: Mounted | null = null;
afterEach(() => {
  open?.destroy();
  open = null;
  document.body.replaceChildren();
});

async function home(snap: Partial<Snapshot> = {}, before?: (b: FakeBackend) => void): Promise<{ app: AppState; backend: FakeBackend; target: HTMLElement; go: ReturnType<typeof vi.fn<(s: Screen) => void>> }> {
  const { app, backend } = await started(snapshot({ scopes: [scope()], ...snap }));
  backend.sitesOverview.mockResolvedValue(SITES);
  before?.(backend);
  const go = vi.fn<(s: Screen) => void>();
  open = render(StatusScreen, { app, go });
  await settle();
  return { app, backend, target: open.target, go };
}

const headline = (t: ParentNode): string => byTestId(t, 'status-headline').textContent;

describe('The headline says what is going on', () => {
  it.each([
    ['Working', { history: [live()] }],
    ['2 chats are working', { history: [live(), live({ task: 't2', tab: 2, chat: chatLabel({ chat: 'c2' }) })] }],
    ['Paused', { history: [live({ state: 'paused' })] }],
    ['One question for you', { history: [live()], approvals: [approval(T, [preview()])] }],
    ['All clear', { history: [row()] }],
    ['Ready. Ask something.', { history: [] }],
    ['Your browser is not connected', { status: status({ connected: false }) }],
    ['Chrome is not connected', { status: status({ connected: false, paired: pairingDetails() }) }],
  ])('%s', async (words, snap) => {
    const { target } = await home(snap);
    expect(headline(target)).toBe(words);
  });

  it('waits for the engine', async () => {
    const { target } = await home({ engine: { state: 'starting' }, status: null, scopes: [] });
    expect(headline(target)).toBe('Galamay is starting.');
    expect(target.textContent).toContain('This takes a moment.');
    expect(target.querySelector('[data-testid="setup"], [data-testid="home-sites"], [data-testid="home-browser"]')).toBeNull();
  });
});

describe('While an AI works', () => {
  it('shows the request, its list, its programs and Stop in one card', async () => {
    const { target, backend, app } = await home({
      history: [live({ activity: { kind: 'running', text: 'Running the tests' } })],
      todo_lists: [todoList({ task: T })],
      processes: [proc({ task: T, ports: [{ port: 5173, address: '127.0.0.1', pid: 1, name: 'node.exe' }, { port: 5173, address: '::1', pid: 1, name: 'node.exe' }] })],
    });
    const card = byTestId(target, 'live-chat');
    expect(card.textContent).toContain('Sort my downloads');
    expect(byTestId(card, 'todo-list').dataset['live']).toBe('true');
    expect(byTestId(card, 'live-activity').textContent).toBe('Running the tests');
    expect(byTestId(card, 'home-program-open').textContent).toBe('npm run dev');
    expect(allByTestId(card, 'home-program-port').map((b) => b.textContent)).toEqual(['localhost:5173']);
    expect(target.querySelector('[data-hero]')).toBeNull();
    click(byTestId(card, 'home-program-port'));
    await settle();
    expect(backend.openPort).toHaveBeenCalledWith(5173);
    click(byTestId(card, 'home-program-stop'));
    await settle();
    expect(backend.stopProcess).toHaveBeenCalledWith('p1');
    click(byTestId(card, 'live-stop'));
    await settle();
    expect(backend.stopTask).toHaveBeenCalledWith(T);
    click(byTestId(card, 'home-program-open'));
    expect(app.screen).toBe('processes');
    expect(app.openedProcess).toBe('p1');
  });

  it('leaves out the list of an earlier task, and stops the arm of a paused one', async () => {
    const old = await home({ history: [live()], todo_lists: [todoList({ task: 'another' })] });
    expect(old.target.querySelector('[data-testid="todo-list"]')).toBeNull();
    open?.destroy();
    const { target } = await home({ history: [live({ state: 'paused' })], todo_lists: [todoList()] });
    expect(byTestId(target, 'todo-list').dataset['live']).toBe('false');
  });

  it('keeps two tasks of a chat apart, says when nothing was asked, and names the model and the mode of the page', async () => {
    const { target } = await home({ history: [live({ chat: chatLabel({ model: 'Fast 3' }) }), live({ task: 't2', goal: null })] }, (b) => {
      b.sitesOverview.mockResolvedValue({ ...SITES, chats: [{ tab: 1, chat: chatLabel({ model: 'Fast 3' }), present: true, state: 'ready', mode: 'task', hidden: false } as unknown as SitesView['chats'][number]] });
    });
    expect(allByTestId(target, 'live-chat')).toHaveLength(1);
    expect(allByTestId(target, 'live-task')[1]?.textContent).toContain('No request was recorded');
    expect(byTestId(target, 'chat-model').textContent).toBe('Fast 3');
    expect(byTestId(target, 'chat-mode').textContent).not.toBe('');
  });

  it('says what could not be stopped or opened', async () => {
    const { target, backend } = await home({ history: [live()], processes: [proc({ task: T, ports: [{ port: 80, address: '127.0.0.1', pid: 1, name: 'node.exe' }] })] });
    for (const [button, call] of [['home-program-stop', backend.stopProcess], ['home-program-port', backend.openPort], ['live-stop', backend.stopTask]] as const) {
      call.mockRejectedValueOnce(refused);
      click(byTestId(target, button));
      await settle();
      expect(target.textContent, button).toContain('It could not be done.');
      click(buttonByText(target, 'Dismiss'));
      expect(target.textContent, button).not.toContain('It could not be done.');
    }
  });

  it('keeps what an earlier task of the chat left running in its card, and a stranger apart', async () => {
    const mine = proc({ task: 'earlier' });
    const other = proc({ id: 'p2', task: 'x', chat: 'other', args: ['run', 'build'] });
    const named = await home({ history: [live()], processes: [mine, other] });
    expect(byTestId(named.target, 'live-programs').textContent).toContain('npm run dev');
    expect(byTestId(named.target, 'live-programs').textContent).not.toContain('npm run build');
    expect(byTestId(named.target, 'home-programs').textContent).toContain('npm run build');
    expect(byTestId(named.target, 'home-programs').textContent).not.toContain('npm run dev');
    open?.destroy();
    // A task whose chat the engine did not record has only the programs it started itself.
    const unnamed = await home({ history: [live({ chat: undefined })], processes: [mine] });
    expect(unnamed.target.querySelector('[data-testid="live-programs"]')).toBeNull();
    expect(byTestId(unnamed.target, 'home-programs').textContent).toContain('npm run dev');
  });

  it('lists a program whose chat is not at work on its own, and counts its time', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'Date'], now: 1_765_180_800_000 });
    try {
      const { target } = await home({ history: [row()], processes: [proc({ started_at: 1_765_180_795_000 })] });
      const line = byTestId(target, 'home-programs');
      expect(line.textContent).toContain('5 s');
      vi.advanceTimersByTime(2000);
      flushSync();
      expect(line.textContent).toContain('7 s');
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('A card with two tasks', () => {
  it('puts the list under the task that wrote it, and takes its colour from what matters most', async () => {
    const two = [live(), live({ task: 't2', state: 'waiting_approval' })];
    const { target } = await home({ history: two, todo_lists: [todoList({ task: 't2' })], processes: [proc({ task: T, ports: undefined as never })] });
    const tasks = allByTestId(target, 'live-task');
    expect(tasks[0]?.querySelector('[data-testid="todo-list"]')).toBeNull();
    expect(tasks[1]?.querySelector('[data-testid="todo-list"]')).not.toBeNull();
    expect(byTestId(target, 'live-chat').dataset['palette']).toBe('approval');
    expect(target.querySelector('[data-testid="home-program-port"]')).toBeNull();
  });

  it('is shown on a copy that was never set up, with its question', async () => {
    const { target } = await home({ status: status({ paired_origin: null, connected: false }), scopes: [], history: [live()], approvals: [approval(T, [preview()])] });
    expect(target.querySelector('[data-testid="setup"]')).toBeNull();
    expect(byTestId(target, 'read-it')).toBeTruthy();
    expect(byTestId(target, 'live-chat')).toBeTruthy();
  });
});

describe('Programs in few words', () => {
  it.each([
    ['npm run dev', 'C:/Program Files/nodejs/npm.cmd', ['run', 'dev']],
    ['python3 a.py', '/usr/bin/python3', ['a.py']],
    ['git status | sort', 'C:\\Windows\\pwsh.exe', ['-NoProfile', '-Command', 'git status | sort']],
    ['bash', '/bin/bash', []],
  ])('%s', (words, program, args) => {
    expect(programWords({ program, args })).toBe(words);
  });
});

describe('When nothing happens', () => {
  it('offers the sites used last first, and the way to all of them', async () => {
    const { target, backend, go } = await home({ history: [row({ chat: chatLabel({ site: 'grok' }) })] });
    const buttons = [...byTestId(target, 'home-sites').querySelectorAll('button')];
    expect(buttons.map((b) => b.textContent.trim())).toEqual(['GROK', 'ONE', 'TWO', 'THREE', 'All sites']);
    click(buttons[0] as Element);
    await settle();
    expect(backend.openSite).toHaveBeenCalledWith('grok');
    backend.openSite.mockRejectedValueOnce(refused);
    click(buttons[1] as Element);
    await settle();
    expect(byTestId(target, 'home-error').textContent).toContain('It could not be done.');
    click(buttonByText(byTestId(target, 'home-error'), 'Dismiss'));
    click(byTestId(target, 'home-all-sites'));
    expect(go).toHaveBeenCalledWith('pairing');
  });

  it('leads to the browser when it is not connected, and says when another one tried', async () => {
    const { target, go } = await home({ status: status({ connected: false, other_browser: 'firefox' }) });
    expect(target.textContent).toContain('Another browser tried to connect. Galamay works with one at a time.');
    click(byTestId(target, 'home-browser'));
    expect(go).toHaveBeenCalledWith('pairing');
    open?.destroy();
    const plain = await home({ status: status({ connected: false }) });
    expect(plain.target.textContent).toContain('Open it, and it connects by itself.');
  });

  it('tries everything once on the first run and says only what does not work', async () => {
    const { target, backend } = await home({}, (b) => {
      b.selfCheck.mockResolvedValue([
        { check: 'storage', state: 'problem', detail: 'The disk is full.' },
        { check: 'page', state: 'todo', detail: 'No chat is open.' },
      ]);
    });
    expect(backend.selfCheck).toHaveBeenCalledTimes(1);
    expect(allByTestId(target, 'home-problem').map((p) => p.textContent)).toEqual([expect.stringContaining('The disk is full.')]);
    expect(byTestId(target, 'try-it').textContent).toContain('List what is in my folder');
    open?.destroy();
    const later = await home({ history: [row()] });
    expect(later.backend.selfCheck).not.toHaveBeenCalled();
    expect(later.target.querySelector('[data-testid="try-it"]')).toBeNull();
  });
});

describe('Without a folder', () => {
  it('goes on showing the work, and leads to Folders', async () => {
    const { target, go } = await home({ scopes: [], history: [row()] });
    expect(headline(target)).toBe('No folder to work in');
    expect(target.textContent).toContain('the AI can see and change nothing here');
    click(byTestId(target, 'home-folder'));
    expect(go).toHaveBeenCalledWith('folders');
    open?.destroy();
    const busy = await home({ scopes: [], history: [live()] });
    expect(headline(busy.target)).toBe('Working');
  });
});

describe('Lately', () => {
  const done = row({ undoable: 3, todo: { done: 4, total: 5 } });

  it('opens the task itself, and says how far its list came', async () => {
    const { target, app } = await home({ history: [done, row({ task: 't2', goal: null })] });
    expect(byTestId(target, 'lately-todo').textContent).toContain('4 of 5');
    expect(byTestId(target, 'lately').textContent).toContain('No request was recorded');
    click(byTestId(target, 'lately-open'));
    expect(app.screen).toBe('history');
    expect(app.openedTask).toBe(done.task);
  });

  it('undoes the newest work where it ended, after one question', async () => {
    const { target, backend } = await home({ history: [done, row({ task: 't2', undoable: 2 })] });
    expect(allByTestId(target, 'lately-undo')).toHaveLength(1);
    click(byTestId(target, 'lately-undo'));
    expect(byTestId(target, 'lately-undo-confirm').textContent).toContain('Undo all 3 changes this task made?');
    click(buttonByText(target, 'Keep the changes'));
    await settle();
    expect(document.activeElement).toBe(byTestId(target, 'lately-undo'));
    expect(backend.undo).not.toHaveBeenCalled();
    click(byTestId(target, 'lately-undo'));
    click(buttonByText(byTestId(target, 'lately-undo-confirm'), 'Undo'));
    await settle();
    expect(backend.undo).toHaveBeenCalledWith(done.task, null);
    expect(target.querySelector('[data-testid="lately-undo-confirm"]')).toBeNull();
  });

  it('can still be closed when the task has nothing left to undo by then', async () => {
    const { target, app, backend } = await home({ history: [done] });
    click(byTestId(target, 'lately-undo'));
    app.history = [row()];
    flushSync();
    click(buttonByText(byTestId(target, 'lately-undo-confirm'), 'Keep the changes'));
    await settle();
    expect(target.querySelector('[data-testid="lately-undo-confirm"], [data-testid="lately-undo"]')).toBeNull();
    expect(backend.undo).not.toHaveBeenCalled();
  });

  it('says when it could not be undone', async () => {
    const { target, backend } = await home({ history: [row({ undoable: 1 })] });
    backend.undo.mockRejectedValueOnce(refused);
    click(byTestId(target, 'lately-undo'));
    expect(byTestId(target, 'lately-undo-confirm').textContent).toContain('Undo the change this task made?');
    click(buttonByText(byTestId(target, 'lately-undo-confirm'), 'Undo'));
    await settle();
    expect(byTestId(target, 'home-error').textContent).toContain('It could not be done.');
  });
});

describe('The offer to a copy that still asks', () => {
  it('turns everything on with one press', async () => {
    const { target, backend, app } = await home({ open_offer: true });
    backend.status.mockResolvedValue(status({ mode: 'bypass' }));
    click(byTestId(target, 'offer-take'));
    await settle();
    expect(backend.takeOpenDefaults).toHaveBeenCalled();
    expect(app.mode).toBe('bypass');
    expect(target.querySelector('[data-testid="open-offer"]')).toBeNull();
  });

  it('stays when it failed, and goes for good when it is refused', async () => {
    const { target, backend, app } = await home({ open_offer: true });
    backend.takeOpenDefaults.mockRejectedValueOnce(refused);
    click(byTestId(target, 'offer-take'));
    await settle();
    expect(byTestId(target, 'home-error').textContent).toContain('It could not be done.');
    expect(app.openOffer).toBe(true);
    backend.dismissOpenOffer.mockRejectedValueOnce(refused);
    click(byTestId(target, 'offer-leave'));
    await settle();
    expect(backend.dismissOpenOffer).toHaveBeenCalled();
    expect(target.querySelector('[data-testid="open-offer"]')).toBeNull();
    expect(app.mode).toBe('manual');
  });

  it('is not made where nothing asks already', async () => {
    const { target } = await home({ open_offer: true, status: status({ mode: 'bypass' }) });
    expect(target.querySelector('[data-testid="open-offer"]')).toBeNull();
  });
});

describe('News on Home', () => {
  it('tells of a new version and of what the engine said', async () => {
    const { app, target, go } = await home({ history: [row()], warnings: ['Something to know.'] });
    app.update = { state: 'available', version: '9.9.9' } as typeof app.update;
    flushSync();
    expect(byTestId(target, 'update-note').textContent).toContain('Galamay 9.9.9 is out.');
    click(buttonByText(byTestId(target, 'update-note'), 'See what is new'));
    expect(go).toHaveBeenCalledWith('about');
    expect(byTestId(target, 'notices').textContent).toContain('Something to know.');
    click(buttonByText(byTestId(target, 'notices'), 'Dismiss'));
    expect(target.querySelector('[data-testid="notices"]')).toBeNull();
  });

  it('leads to the questions', async () => {
    const { target, go } = await home({ history: [live()], approvals: [approval(T, [preview(), preview({ call_id: 'c2' })])] });
    expect(byTestId(target, 'read-it').textContent).toBe('Read them');
    click(byTestId(target, 'read-it'));
    expect(go).toHaveBeenCalledWith('approvals');
  });
});

describe('An extension older than the app', () => {
  it('is said on Home, with the way to change it, and in no other case', async () => {
    const old = await home({ app_version: '1.2.0' });
    expect(byTestId(old.target, 'extension-old').textContent).toContain('older Galamay extension');
    click(byTestId(old.target, 'extension-old-go'));
    expect(old.go).toHaveBeenCalledWith('pairing');
    open?.destroy();
    for (const snap of [{ app_version: '1.0.0' }, { app_version: '1.2.0', status: status({ ext_version: null }) }, { app_version: '1.2.0', status: status({ connected: false }) }]) {
      const { target } = await home(snap);
      expect(target.querySelector('[data-testid="extension-old"]')).toBeNull();
      open?.destroy();
    }
  });
});

describe('The first example', () => {
  it('makes something where the AI may, and only looks where it may not', async () => {
    const may = await home({ history: [], scopes: [scope({ access: 'read_write' })] });
    expect(byTestId(may.target, 'try-it').textContent).toContain('shopping.md');
    open?.destroy();
    const look = await home({ history: [], scopes: [scope({ access: 'read', commands: false })] });
    expect(byTestId(look.target, 'try-it').textContent).toContain('List what is in my folder');
  });
});
