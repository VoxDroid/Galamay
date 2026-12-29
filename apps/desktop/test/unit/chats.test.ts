// Which chat a task, an approval, a process or a task list belongs to: the
// words for it, the History filter by site, the pairing's details and its
// name, and the AI's task list.
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import HistoryScreen from '../../src/screens/HistoryScreen.svelte';
import PairingScreen from '../../src/screens/PairingScreen.svelte';
import ProcessesScreen from '../../src/screens/ProcessesScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import ChatName from '../../src/lib/components/ChatName.svelte';
import TodoListView from '../../src/lib/components/TodoListView.svelte';
import { CHAT_TITLE_SHOWN, NO_SITE, chatKey, chatWords, groupByChat, siteKey, sitesIn, todoListFor } from '../../src/lib/chat.ts';
import { ANY_SITE, filterHistory } from '../../src/lib/history.ts';
import { REFRESH_DELAY_MS } from '../../src/lib/state.svelte.ts';
import { browserText, todoLook, whenMs } from '../../src/lib/text.ts';
import {
  HOSTILE,
  allByTestId,
  approval,
  byTestId,
  chatLabel,
  click,
  entry,
  injected,
  pairingDetails,
  preview,
  proc,
  render,
  row,
  settle,
  snapshot,
  started,
  status,
  todoList,
} from './helpers.ts';

const T1 = 't00000000000000a1';
const T2 = 't00000000000000b2';
const GEMINI = chatLabel({ chat: 'chat2', site: 'gemini', site_name: 'Gemini', title: 'Plan the release' });

function type(el: HTMLInputElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

describe('The words for a chat', () => {
  it('names the site and the title', () => {
    const w = chatWords(chatLabel(), 2);
    expect(w.text).toBe('Grok: Fix the importer');
    expect(w.full).toBe('Grok: Fix the importer');
    expect(w.site).toBe('Grok');
    expect(w.title).toBe('Fix the importer');
    expect(w.fallback).toBeNull();
    expect(w.cut).toBe(false);
  });

  it('names the site alone when the page showed no title', () => {
    expect(chatWords(chatLabel({ title: null }), 2).text).toBe('Grok');
    expect(chatWords(chatLabel({ title: '   ' }), 2).text).toBe('Grok');
  });

  it("uses the site's id when the extension gave no name for it", () => {
    expect(chatWords(chatLabel({ site_name: null }), 2).text).toBe('grok: Fix the importer');
  });

  it('falls back to the chat and its tab when the engine knows neither site nor title', () => {
    expect(chatWords({ chat: 'chat2' }, 2).text).toBe('chat2, tab 2');
    expect(chatWords({ chat: 'chat2' }, 2).fallback).toBe('chat2, tab 2');
    expect(chatWords({ chat: 'chat2' }).text).toBe('chat2');
    expect(chatWords({ chat: '' }, 3, 'chat3').text).toBe('chat3, tab 3');
    expect(chatWords(null, 4).text).toBe('tab 4');
    expect(chatWords(undefined).text).toBe('Chat not recorded');
  });

  it('cuts a long title and keeps all of it for the tooltip', () => {
    const long = 'Importer '.repeat(30).trim();
    const w = chatWords(chatLabel({ title: long }));
    expect(w.cut).toBe(true);
    expect(Array.from(w.title ?? '').length).toBeLessThanOrEqual(CHAT_TITLE_SHOWN);
    expect(w.title?.endsWith('\u{2026}')).toBe(true);
    expect(w.full).toBe(`Grok: ${long}`);
  });

  it('shows hidden and direction-changing characters of a title as escapes, on one line', () => {
    const w = chatWords(chatLabel({ title: 'Invoice\u{202E}txt.exe\nsecond line' }));
    expect(w.title).toBe('Invoice\\u{202E}txt.exe second line');
    expect(w.full).not.toContain('\u{202E}');
    expect(w.full).not.toContain('\n');
  });

  it('tells chats apart by id and site, and by tab when there is no id', () => {
    expect(chatKey(chatLabel())).toBe(chatKey(chatLabel({ title: 'Renamed since' })));
    expect(chatKey(chatLabel())).not.toBe(chatKey(GEMINI));
    expect(chatKey(chatLabel())).not.toBe(chatKey(chatLabel({ site: 'gemini' })));
    expect(chatKey(null, 3)).toBe('tab:3');
    expect(chatKey(null)).toBe('unknown');
  });

  it('groups live tasks under their chats, in the order the chats first appear', () => {
    const rows = [
      row({ task: 'a', chat: chatLabel(), tab: 1 }),
      row({ task: 'b', chat: GEMINI, tab: 2 }),
      row({ task: 'c', chat: chatLabel(), tab: 1 }),
      row({ task: 'd' }),
    ];
    const groups = groupByChat(rows);
    expect(groups.map((g) => g.rows.map((r) => r.task))).toEqual([['a', 'c'], ['b'], ['d']]);
    expect(groups[1]?.chat?.site_name).toBe('Gemini');
    expect(groups[2]?.chat).toBeNull();
  });

  it("finds a chat's task list by the chat's id, and not another site's", () => {
    const lists = [todoList(), todoList({ chat: GEMINI, items: [{ text: 'Tag the build', status: 'todo' }] })];
    expect(todoListFor(lists, chatLabel({ title: 'Renamed since' }))?.items).toHaveLength(3);
    expect(todoListFor(lists, GEMINI)?.items[0]?.text).toBe('Tag the build');
    expect(todoListFor(lists, chatLabel({ site: 'gemini' }))).toBeNull();
    expect(todoListFor(lists, { chat: 'chat9' })).toBeNull();
    expect(todoListFor(lists, { chat: '' })).toBeNull();
    expect(todoListFor(lists, null)).toBeNull();
    expect(todoListFor([todoList({ items: [] })], chatLabel())).toBeNull();
  });

  it('gives each status of a task list item a word and the glyph of that state', () => {
    expect(todoLook('todo')).toEqual({ palette: 'waiting', glyph: 'waiting', word: 'to do' });
    expect(todoLook('doing')).toEqual({ palette: 'running', glyph: 'running', word: 'in progress' });
    expect(todoLook('done')).toEqual({ palette: 'done', glyph: 'done', word: 'done' });
    expect(todoLook('later-status').word).toBe('to do');
  });

  it('says which browser is paired from what the extension reported', () => {
    expect(browserText({ browser: 'Chrome', browser_version: '131', platform: 'Windows' })).toBe('Chrome 131 on Windows');
    expect(browserText({ browser: 'Edge' })).toBe('Edge');
    expect(browserText({ browser: 'Brave', platform: 'Linux' })).toBe('Brave on Linux');
    expect(browserText({ browser: 'Chro\u{202E}me', browser_version: '1' })).toBe('Chro\\u{202E}me 1');
    expect(browserText({ browser: '  ' })).toBeNull();
    expect(browserText(null)).toBeNull();
  });
});

describe('The chat name on screen', () => {
  it('shows the site as a label, then the title, with the whole name as the tooltip', () => {
    const long = 'Importer '.repeat(30).trim();
    const { target } = render(ChatName, { chat: chatLabel({ title: long }), tab: 1 });
    const name = byTestId(target, 'chat-name');
    expect(byTestId(name, 'chat-site').textContent).toBe('Grok');
    expect(byTestId(name, 'chat-title').textContent.endsWith('\u{2026}')).toBe(true);
    expect(name.getAttribute('title')).toBe(`Grok: ${long}`);
    expect(name.getAttribute('data-cut')).toBe('true');
    expect(name.textContent.startsWith('Grok: Importer')).toBe(true);
  });

  it('shows a title from a web page as text, never as markup', () => {
    const { target } = render(ChatName, { chat: chatLabel({ site_name: HOSTILE.script, title: HOSTILE.html }) });
    expect(injected(target)).toEqual([]);
    expect(window.__pwned).toBeUndefined();
    expect(byTestId(target, 'chat-title').textContent).toContain('<img src=x');
    expect(byTestId(target, 'chat-site').textContent).toContain('<script>');
  });

  it('reads as the chat and its tab when there is no site and no title', () => {
    const { target } = render(ChatName, { chat: { chat: 'chat2' }, tab: 2 });
    expect(byTestId(target, 'chat-name').textContent).toBe('chat2, tab 2');
    expect(target.querySelector('[data-testid="chat-site"]')).toBeNull();
  });
});

describe('Chats on Status', () => {
  it('lists two tasks on two sites under their own chats', async () => {
    const { app } = await started(
      snapshot({
        history: [
          row({ task: T1, goal: 'Fix the date column', state: 'running', live: true, chat: chatLabel(), tab: 1 }),
          row({ task: T2, goal: 'Write the release notes', state: 'waiting_approval', live: true, chat: GEMINI, tab: 2 }),
          row({ task: 't3', goal: 'An older task', chat: chatLabel(), tab: 1 }),
        ],
      }),
    );
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    expect(byTestId(target, 'live-chats-count').textContent).toBe('2 chats are working at the same time. Each is listed with its own tasks.');
    const groups = allByTestId(target, 'live-chat');
    expect(groups).toHaveLength(2);
    expect(byTestId(groups[0] as HTMLElement, 'chat-name').textContent).toBe('Grok: Fix the importer');
    expect(groups[0]?.textContent).toContain('Fix the date column');
    expect(groups[0]?.textContent).not.toContain('Write the release notes');
    expect(byTestId(groups[1] as HTMLElement, 'chat-name').textContent).toBe('Gemini: Plan the release');
    expect(groups[1]?.textContent).toContain('Write the release notes');
    // A task that ended is under Lately, not with the running ones.
    expect(groups.some((g) => g.textContent.includes('An older task'))).toBe(false);
    expect(byTestId(target, 'lately').textContent).toContain('An older task');
    expect(byTestId(target, 'lately').textContent).not.toContain('Fix the date column');
  });

  it('puts two tasks of one chat under one heading, without the note about several chats', async () => {
    const { app } = await started(
      snapshot({
        history: [
          row({ task: T1, goal: 'First', state: 'running', live: true, chat: chatLabel(), tab: 1 }),
          row({ task: T2, goal: 'Second', state: 'paused', live: true, chat: chatLabel(), tab: 1 }),
        ],
      }),
    );
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    expect(allByTestId(target, 'live-chat')).toHaveLength(1);
    expect(allByTestId(target, 'live-task')).toHaveLength(2);
    expect(target.querySelector('[data-testid="live-chats-count"]')).toBeNull();
  });

  it('names a task whose chat the engine did not record by its tab', async () => {
    const { app } = await started(snapshot({ history: [row({ task: T1, state: 'running', live: true, chat: { chat: 'chat2' }, tab: 2 })] }));
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    expect(byTestId(target, 'chat-name').textContent).toBe('chat2, tab 2');
  });

  it("shows the AI's task list with the chat it belongs to, and only there", async () => {
    const { app } = await started(
      snapshot({
        history: [
          row({ task: T1, state: 'running', live: true, chat: chatLabel(), tab: 1 }),
          row({ task: T2, state: 'running', live: true, chat: GEMINI, tab: 2 }),
        ],
        todo_lists: [todoList()],
      }),
    );
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    const groups = allByTestId(target, 'live-chat');
    const list = byTestId(groups[0] as HTMLElement, 'todo-list');
    expect(allByTestId(list, 'todo-item').map((i) => i.textContent.replace(/\s+/g, ' ').trim())).toEqual([
      'done Read the importer',
      'in progress Fix the date column',
      'to do Run the tests',
    ]);
    expect(byTestId(list, 'todo-count').textContent.replace(/\s+/g, ' ').trim()).toBe(
      '1 of 3 items done. The AI writes this list for itself; it cannot be changed here.',
    );
    expect(list.querySelectorAll('input, button, select, textarea')).toHaveLength(0);
    expect(groups[1]?.querySelector('[data-testid="todo-list"]')).toBeNull();
  });

  it('says who is paired by the name the user gave, with the browser', async () => {
    const { app } = await started(snapshot({ status: status({ paired: pairingDetails({ name: 'Work laptop' }) }) }));
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    expect(byTestId(target, 'status-paired-with').textContent).toBe('Paired with Work laptop');
    expect(target.textContent).toContain('Chrome 131 on Windows');
    const plain = await started(snapshot({ status: status({ paired: pairingDetails() }) }));
    const second = render(StatusScreen, { app: plain.app, go: vi.fn() });
    expect(byTestId(second.target, 'status-paired-with').textContent).toBe('Paired with the extension in Chrome 131 on Windows');
    const bare = await started();
    const third = render(StatusScreen, { app: bare.app, go: vi.fn() });
    expect(byTestId(third.target, 'status-paired-with').textContent).toBe('Paired with the extension');
  });
});

describe('The task list on screen', () => {
  it("shows an item's text as text, and a status it does not know as not started", () => {
    const { target } = render(TodoListView, { list: todoList({ items: [{ text: HOSTILE.html, status: 'blocked' }] }) });
    expect(injected(target)).toEqual([]);
    const item = byTestId(target, 'todo-item');
    expect(item.textContent).toContain('<img src=x');
    expect(item.textContent).toContain('to do');
    expect(byTestId(target, 'todo-count').textContent).toContain('0 of 1 item done.');
  });
});

describe('Chats on Approvals', () => {
  it('names the site and the chat each request came from', async () => {
    const { app } = await started(
      snapshot({
        approvals: [approval(T1, [preview()], chatLabel()), approval(T2, [preview({ call_id: 'c2' })], GEMINI)],
        history: [row({ task: T1, goal: 'Fix the date column' }), row({ task: T2, goal: 'Write the release notes' })],
      }),
    );
    const { target } = render(ApprovalsScreen, { app });
    expect(allByTestId(target, 'approval-chat').map((p) => p.textContent.replace(/\s+/g, ' ').trim())).toEqual([
      'From the chat Grok: Fix the importer',
      'From the chat Gemini: Plan the release',
    ]);
  });

  it('falls back to the tab when the request carries no chat', async () => {
    const { app } = await started(snapshot({ approvals: [approval(T1, [preview()])], history: [row({ task: T1 })] }));
    const { target } = render(ApprovalsScreen, { app });
    expect(byTestId(target, 'approval-chat').textContent.replace(/\s+/g, ' ').trim()).toBe('From the chat tab 1');
  });
});

describe('Chats in History', () => {
  const rows = [
    row({ task: 't1', goal: 'Fix the date column', chat: chatLabel(), tab: 1 }),
    row({ task: 't2', goal: 'Write the release notes', chat: GEMINI, tab: 2 }),
    row({ task: 't3', goal: 'Sort the downloads', chat: chatLabel({ chat: 'chat7', title: 'Tidy up' }), tab: 3 }),
    row({ task: 't4', goal: 'From before sites were recorded' }),
  ];
  const ids = (r: { task: string }[]): string[] => r.map((x) => x.task);

  it('lists the sites present by name with counts, rows without a site last', () => {
    expect(sitesIn(rows)).toEqual([
      { site: 'gemini', name: 'Gemini', count: 1 },
      { site: 'grok', name: 'Grok', count: 2 },
      { site: '', name: NO_SITE, count: 1 },
    ]);
    expect(siteKey(chatLabel({ site: null }))).toBe('Grok');
    expect(siteKey(null)).toBe('');
  });

  it('narrows to one site, alone and together with words and a state', () => {
    expect(ids(filterHistory(rows, '', 'all', ANY_SITE))).toEqual(['t1', 't2', 't3', 't4']);
    expect(ids(filterHistory(rows, '', 'all', 'grok'))).toEqual(['t1', 't3']);
    expect(ids(filterHistory(rows, 'sort', 'all', 'grok'))).toEqual(['t3']);
    expect(ids(filterHistory(rows, '', 'failed', 'grok'))).toEqual([]);
    expect(ids(filterHistory(rows, '', 'all', ''))).toEqual(['t4']);
  });

  it("finds a task by words of its chat's title or its site", () => {
    expect(ids(filterHistory(rows, 'importer', 'all'))).toEqual(['t1']);
    expect(ids(filterHistory(rows, 'gemini release', 'all'))).toEqual(['t2']);
  });

  it('shows each row with its chat and filters by site from the list', async () => {
    const { app } = await started(snapshot({ history: rows }));
    const { target } = render(HistoryScreen, { app });
    expect(allByTestId(target, 'history-chat').map((c) => c.textContent)).toEqual(['Grok: Fix the importer', 'Gemini: Plan the release', 'Grok: Tidy up']);
    const site = byTestId<HTMLSelectElement>(target, 'history-site');
    expect([...site.options].map((o) => o.textContent)).toEqual(['Any site', 'Gemini (1)', 'Grok (2)', `${NO_SITE} (1)`]);
    site.value = 'grok';
    site.dispatchEvent(new Event('change', { bubbles: true }));
    flushSync();
    expect(byTestId(target, 'history-count').textContent.trim()).toBe('2 of 4 tasks, newest first.');
    expect(allByTestId(target, 'history-row').map((r) => r.getAttribute('data-task'))).toEqual(['t1', 't3']);
    click(byTestId(target, 'history-clear'));
    expect(byTestId(target, 'history-count').textContent.trim()).toBe('4 tasks, newest first.');
    expect(site.value).toBe(ANY_SITE);
  });

  it("names the chat in the opened task and shows the AI's task list for it", async () => {
    const { app, backend } = await started(snapshot({ history: rows, todo_lists: [todoList()] }));
    backend.journal.mockResolvedValue([entry()]);
    backend.taskTodo.mockResolvedValue(todoList());
    const { target } = render(HistoryScreen, { app });
    click(allByTestId(target, 'history-row')[0]?.querySelector('.row-btn') as Element);
    await settle();
    const detail = byTestId(target, 'task-detail');
    expect(byTestId(detail, 'task-chat').textContent.replace(/\s+/g, ' ').trim()).toBe('From the chat Grok: Fix the importer');
    expect(allByTestId(detail, 'todo-item')).toHaveLength(3);
  });

  it("takes the chat from a task's steps when the task record has none", async () => {
    const { app, backend } = await started(snapshot({ history: [row({ task: 't4', goal: 'From before sites were recorded' })] }));
    backend.journal.mockResolvedValue([entry({ chat: GEMINI })]);
    const { target } = render(HistoryScreen, { app });
    expect(target.querySelector('[data-testid="history-chat"]')).toBeNull();
    click(byTestId(target, 'history-row').querySelector('.row-btn') as Element);
    await settle();
    expect(byTestId(target, 'task-chat').textContent).toContain('Gemini: Plan the release');
  });
});

describe('Chats on Processes', () => {
  it('names the site and the chat of each program when several chats have programs', async () => {
    const { app } = await started(
      snapshot({ processes: [proc({ chat: 'chat2', tab: 2, chat_label: GEMINI }), proc({ id: 'p2', task: 't2', chat: 'chat3', tab: 3 })] }),
    );
    const { target } = render(ProcessesScreen, { app });
    expect(allByTestId(target, 'process-chat').map((c) => c.textContent)).toEqual(['Gemini: Plan the release', 'chat3, tab 3']);
  });

  it('names a chat without a label by its id, and none of an earlier run', async () => {
    const { app } = await started(
      snapshot({
        processes: [
          proc({ chat: '', tab: 2 }),
          proc({ id: 'p2', task: 't2', chat: 'chat5', tab: null, chat_label: { chat: '' } }),
          proc({ id: '', task: 't0', step: 2, chat: 'chat9', running: false, earlier: true }),
        ],
      }),
    );
    const { target } = render(ProcessesScreen, { app });
    expect(allByTestId(target, 'process-chat').map((c) => c.textContent)).toEqual(['tab 2', 'chat5']);
  });
});

describe('The paired browser', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('shows the browser, the extension version, when it paired and when it last connected', async () => {
    const details = pairingDetails();
    const { app } = await started(snapshot({ status: status({ paired: details }) }));
    const { target } = render(PairingScreen, { app });
    expect(byTestId(target, 'pairing-browser').textContent.trim()).toBe('Chrome 131 on Windows');
    expect(byTestId(target, 'pairing-ext-version').textContent.trim()).toBe('1.0.0');
    expect(byTestId(target, 'pairing-paired-at').textContent.trim()).toBe(whenMs(details.paired_at));
    expect(byTestId(target, 'pairing-last-connected').textContent.trim()).toBe(whenMs(details.last_connected_at ?? 0));
    expect(byTestId(target, 'pairing-name-value').textContent).toBe('No name given');
    expect(byTestId(target, 'pairing-rename').textContent).toBe('Give it a name');
    expect(target.querySelector('[data-testid="pairing-name-clear"]')).toBeNull();
  });

  it('says what is not known for a pairing made before these were recorded', async () => {
    const { app } = await started(
      snapshot({
        status: status({ ext_version: null, connected: false, paired: { origin: 'chrome-extension://abcdefghijklmnopabcdefghijklmnop', paired_at: 0 } }),
      }),
    );
    const { target } = render(PairingScreen, { app });
    expect(byTestId(target, 'pairing-browser').textContent.trim()).toBe('The extension has not said which browser it runs in.');
    expect(byTestId(target, 'pairing-ext-version').textContent.trim()).toBe('Not known until it connects');
    expect(byTestId(target, 'pairing-paired-at').textContent.trim()).toBe('Not recorded: it paired before Galamay kept the time');
    expect(byTestId(target, 'pairing-last-connected').textContent.trim()).toBe('Not since it paired');
  });

  it("shows the extension's words about its browser as text", async () => {
    const { app } = await started(
      snapshot({ status: status({ paired: pairingDetails({ name: HOSTILE.html, client: { browser: HOSTILE.script, platform: 'Win\u{202E}dows' } }) }) }),
    );
    const { target } = render(PairingScreen, { app });
    expect(injected(target)).toEqual([]);
    expect(byTestId(target, 'pairing-browser').textContent).toContain('<script>');
    expect(byTestId(target, 'pairing-browser').textContent).toContain('Win\\u{202E}dows');
    expect(byTestId(target, 'pairing-name-value').textContent).toContain('<img src=x');
  });

  it('gives the pairing a name, renames it and clears it', async () => {
    const { app, backend } = await started(snapshot({ status: status({ paired: pairingDetails() }) }));
    const { target } = render(PairingScreen, { app });
    click(byTestId(target, 'pairing-rename'));
    type(byTestId<HTMLInputElement>(target, 'pairing-name-input'), '  Work laptop  ');
    byTestId(target, 'pairing-name').querySelector('form')?.requestSubmit();
    await settle();
    expect(backend.renamePairing).toHaveBeenCalledWith('Work laptop');
    expect(byTestId(target, 'pairing-name-value').textContent).toBe('Work laptop');
    expect(byTestId(target, 'pairing-rename').textContent).toBe('Rename');
    expect(target.querySelector('[data-testid="pairing-name-input"]')).toBeNull();

    click(byTestId(target, 'pairing-rename'));
    expect(byTestId<HTMLInputElement>(target, 'pairing-name-input').value).toBe('Work laptop');
    click(byTestId(target, 'pairing-name-cancel'));
    expect(backend.renamePairing).toHaveBeenCalledTimes(1);
    expect(byTestId(target, 'pairing-name-value').textContent).toBe('Work laptop');

    click(byTestId(target, 'pairing-name-clear'));
    await settle();
    expect(backend.renamePairing).toHaveBeenLastCalledWith(null);
    expect(byTestId(target, 'pairing-name-value').textContent).toBe('No name given');
  });

  it('saves an emptied name as no name', async () => {
    const { app, backend } = await started(snapshot({ status: status({ paired: pairingDetails({ name: 'Work laptop' }) }) }));
    const { target } = render(PairingScreen, { app });
    click(byTestId(target, 'pairing-rename'));
    type(byTestId<HTMLInputElement>(target, 'pairing-name-input'), '   ');
    byTestId(target, 'pairing-name').querySelector('form')?.requestSubmit();
    await settle();
    expect(backend.renamePairing).toHaveBeenCalledWith(null);
    expect(byTestId(target, 'pairing-name-value').textContent).toBe('No name given');
  });

  it('refuses a name longer than 40 characters before asking the engine, and shows what the engine refuses', async () => {
    const { app, backend } = await started(snapshot({ status: status({ paired: pairingDetails() }) }));
    const { target } = render(PairingScreen, { app });
    click(byTestId(target, 'pairing-rename'));
    const input = byTestId<HTMLInputElement>(target, 'pairing-name-input');
    type(input, 'a'.repeat(41));
    byTestId(target, 'pairing-name').querySelector('form')?.requestSubmit();
    await settle();
    expect(backend.renamePairing).not.toHaveBeenCalled();
    expect(byTestId(target, 'pairing-name-error').textContent).toContain('A name can have at most 40 characters; this one has 41.');

    backend.renamePairing.mockRejectedValueOnce({ code: 'changed', message: 'No browser is paired any more, so there is nothing to name.' });
    type(input, 'Work laptop');
    byTestId(target, 'pairing-name').querySelector('form')?.requestSubmit();
    await settle();
    expect(byTestId(target, 'pairing-name-error').textContent).toContain('No browser is paired any more');
    expect(byTestId(target, 'pairing-name-input')).toBeTruthy();
  });
});

describe('The state follows chats, the pairing name and task lists', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('reads the task lists again when a task changes or a call gets a card', async () => {
    const { app, backend } = await started();
    expect(app.todoLists).toEqual([]);
    backend.todoLists.mockResolvedValue([todoList()]);
    backend.emit({ kind: 'engine', event: { event: 'cards', task: T1, tab: 1, cards: [] } });
    await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
    expect(app.todoLists).toHaveLength(1);
    backend.todoLists.mockResolvedValue([]);
    backend.emit({ kind: 'engine', event: { event: 'task', task: T1, tab: 1, state: 'done', goal: 'x', chat: chatLabel() } });
    await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
    expect(app.todoLists).toEqual([]);
  });

  it('takes the task lists of the snapshot, and none from an app that sends none', async () => {
    const { app } = await started(snapshot({ todo_lists: [todoList()] }));
    expect(app.todoLists[0]?.chat.site_name).toBe('Grok');
    // The sample snapshot has no `todo_lists`, as an app built before them sends.
    const second = await started();
    expect(second.app.todoLists).toEqual([]);
  });

  it('keeps the name the engine put in force and reads the status again', async () => {
    const { app, backend } = await started(snapshot({ status: status({ paired: pairingDetails() }) }));
    backend.status.mockClear();
    backend.status.mockResolvedValue(status({ paired: pairingDetails({ name: 'Work laptop' }) }));
    const r = await app.renamePairing('Work laptop');
    expect(r.ok).toBe(true);
    expect(app.status?.paired?.name).toBe('Work laptop');
    await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
    expect(backend.status).toHaveBeenCalledTimes(1);
  });

  it('reads the status again when a rename is refused, so an ended pairing shows as ended', async () => {
    const { app, backend } = await started(snapshot({ status: status({ paired: pairingDetails() }) }));
    backend.renamePairing.mockRejectedValueOnce({ code: 'changed', message: 'No browser is paired any more, so there is nothing to name.' });
    backend.status.mockResolvedValue(status({ paired_origin: null, paired: null, connected: false }));
    const r = await app.renamePairing('Work laptop');
    expect(r.ok).toBe(false);
    await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
    expect(app.status?.paired).toBeNull();
  });
});
