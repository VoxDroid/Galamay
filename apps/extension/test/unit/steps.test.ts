// @vitest-environment jsdom
/**
 * The steps of a task: a finished one is one line that opens, an ended task
 * shows first what it did, and paths break only after separators with a
 * shared folder named once. An approval says each fact once.
 */
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ApprovalView from '../../src/ui/components/ApprovalView.svelte';
import CardItem from '../../src/ui/components/CardItem.svelte';
import ChatLimitsLine from '../../src/ui/components/ChatLimitsLine.svelte';
import PathText from '../../src/ui/components/PathText.svelte';
import Receipt from '../../src/ui/components/Receipt.svelte';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';
import { changedFiles, changedNothing, commandsRun } from '../../src/ui/lib/receipt.ts';
import { baseName, commonFolder, displayPath, piecesText, segments, setPathStyle } from '../../src/ui/lib/visible.ts';
import { saysMore } from '../../src/ui/lib/text.ts';
import { applyTaskState, emptyState } from '../../src/background/state.ts';
import type { Card, ChatLimits } from '../../src/shared/protocol.ts';
import { all, clear, click, one, show, words } from './component-fake.svelte.ts';
import { call, card, task } from './panel-world.ts';

afterEach(() => {
  clear();
  setPathStyle('posix');
  vi.useRealTimers();
});

const noop = (): void => undefined;
const step = (n: number, more: Partial<Card> = {}): Card => card({ id: `t1:1:${String(n)}`, call_id: String(n), ...more });

describe('paths on screen', () => {
  const groups = (p: string): string[] => segments(displayPath(p).head).map(piecesText);

  it('are cut into one group per name, each ending after its separator', () => {
    expect(groups('/home/u/my-long-folder/a b.txt')).toEqual(['/', 'home/', 'u/', 'my-long-folder/', 'a b.txt']);
    expect(groups('C:\\Users\\u\\x\\')).toEqual(['C:\\', 'Users\\', 'u\\', 'x\\']);
    // A separator written as an escape is part of the name it stands in.
    expect(groups('a\\u{5C}b/c')).toEqual(['a\\u{5C}b/', 'c']);
    expect(groups('\u202E/x')).toEqual(['\\u{202E}/', 'x']);
    expect(segments([])).toEqual([]);
  });

  it('keep their words as they are', () => {
    show(PathText, { value: '/home/u/a-b/c.txt' });
    expect(document.querySelector('.path .mono')?.textContent).toBe('/home/u/a-b/c.txt');
    expect(document.querySelectorAll('.seg')).toHaveLength(5);
  });

  it('name the last part, of a folder too', () => {
    expect(baseName('/a/b.txt')).toBe('b.txt');
    expect(baseName('C:\\a\\b\\')).toBe('b');
    expect(baseName('/')).toBe('/');
  });

  it('name a shared folder once, only when there is one below the root', () => {
    expect(commonFolder(['/home/u/p/a.txt', '/home/u/p/sub/b.txt'])).toEqual({ folder: '/home/u/p', names: ['a.txt', 'sub/b.txt'] });
    expect(commonFolder(['C:\\work\\x\\a', 'C:\\work\\x\\b'])).toEqual({ folder: 'C:\\work\\x', names: ['a', 'b'] });
    expect(commonFolder(['/home/u/p', '/home/u/p/a'])).toEqual({ folder: '/home/u', names: ['p', 'p/a'] });
    expect(commonFolder(['/a/x', '/b/y'])).toBeNull();
    expect(commonFolder(['C:\\a', 'C:\\b'])).toBeNull();
    expect(commonFolder(['/home/u/a'])).toBeNull();
    expect(commonFolder([])).toBeNull();
  });
});

describe('a step', () => {
  const line = (more: Partial<Card>) => {
    show(CardItem, { card: card(more) });
    const details = document.querySelector('details') as HTMLDetailsElement;
    return { open: details.open, about: words('card-about'), status: words('card-status') };
  };

  it.each<[Card['status'], boolean]>([
    ['done', false],
    ['waiting', false],
    ['skipped', false],
    ['undone', false],
    ['running', true],
    ['needs_approval', true],
    ['failed', true],
    ['blocked', true],
    ['denied', true],
  ])('that is %s starts open: %s', (status, open) => {
    expect(line({ status }).open).toBe(open);
  });

  it('closes once it has finished', () => {
    const live = show(CardItem, { card: card({ status: 'running' }) });
    live['card'] = card({ status: 'done' });
    flushSync();
    expect((document.querySelector('details') as HTMLDetailsElement).open).toBe(false);
    // Done is said, and not drawn as a chip.
    expect(words('card-status')).toBe('done');
    expect(one('card-status')?.className).toBe('visually-hidden');
  });

  it('is named by its files for a file tool, else by its summary', () => {
    expect(line({ tool: 'fs.write', paths: ['/home/u/p/notes.txt'] }).about).toBe('notes.txt');
    clear();
    expect(line({ tool: 'fs.move', paths: ['/p/a.txt', '/p/b.txt'] }).about).toBe('a.txt, b.txt');
    clear();
    expect(line({ tool: 'fs.delete', paths: ['/p/a', '/p/b', '/p/c', '/p/d'] }).about).toBe('a, b, 2 more');
    clear();
    expect(line({ tool: 'proc.run', summary: 'Run npm test', paths: ['/p'] }).about).toBe('Run npm test');
    clear();
    expect(line({ tool: 'fs.write', summary: 'Write x', paths: [] }).about).toBe('Write x');
  });

  it('names the folder of a list of whole paths once', () => {
    show(CardItem, { card: card({ detail: { kind: 'list', items: ['/home/u/p/a', '/home/u/p/b/c'] } }) });
    expect(words('card-folder')).toBe('In /home/u/p');
    expect([...document.querySelectorAll('[data-testid="card-items"] li')].map((li) => li.textContent.trim())).toEqual(['a', 'b/c']);
    clear();
    show(CardItem, { card: card({ detail: { kind: 'list', items: ['report.pdf (file)', '/home/u/p/b'] } }) });
    expect(one('card-folder')).toBeNull();
    clear();
    show(CardItem, { card: card({ detail: { kind: 'list' } }) });
    expect(one('card-folder')).toBeNull();
    clear();
    setPathStyle('windows');
    show(CardItem, { card: card({ detail: { kind: 'list', items: ['C:/work/x/a/b', 'C:/work/x/c'] } }) });
    expect(words('card-folder')).toBe('In C:\\work\\x');
    expect(words('card-items')).toContain('a\\b');
  });
});

describe('what an ended task did', () => {
  const cards = [
    step(1, { tool: 'fs.write', paths: ['/p/w.txt'] }),
    step(2, { tool: 'fs.copy', paths: ['/p/from.txt', '/p/copy.txt'] }),
    step(3, { tool: 'fs.move', paths: ['/p/a.txt', '/p/moved.txt'] }),
    step(4, { tool: 'fs.edit', paths: ['/p/w.txt'] }),
    step(5, { tool: 'fs.read', paths: ['/p/read.txt'] }),
    step(6, { tool: 'fs.delete', status: 'failed', paths: ['/p/kept.txt'] }),
    step(7, { tool: 'fs.mkdir' }),
    step(8, { tool: 'proc.run' }),
    step(9, { tool: 'proc.shell', status: 'failed' }),
    step(10, { tool: 'proc.run', status: 'denied' }),
  ];

  it('counts each changed file once, a copy or a move by where it went, and the commands that ran', () => {
    expect(changedFiles(cards)).toEqual({ files: ['/p/w.txt', '/p/copy.txt', '/p/moved.txt'], unnamed: 1 });
    expect(commandsRun(cards)).toBe(2);
    expect(changedFiles([step(1, { tool: 'fs.copy' })])).toEqual({ files: [], unnamed: 1 });
  });

  const receipt = (more: Parameters<typeof task>[0], elapsed: number | null = 65_000) =>
    show(Receipt, { task: task({ state: 'done', ...more }), connected: true, undo: noop, elapsed });

  it('says it in short, with the shared folder once and Undo', () => {
    const undo = vi.fn();
    show(Receipt, { task: task({ state: 'done', cards }), connected: true, undo, elapsed: 65_000 });
    expect(words('receipt-changed')).toBe('4 files or folders changed');
    expect(one('receipt-partial')).toBeNull();
    expect(words('receipt-commands')).toBe('2 commands run');
    expect(words('receipt-failed')).toBe('3 steps did not run or failed');
    expect(words('receipt-time')).toBe('1 min 5 s');
    expect(words('receipt-folder')).toBe('In /p');
    expect(all('receipt-file').map((e) => e.textContent.trim())).toEqual(['w.txt', 'copy.txt', 'moved.txt']);
    expect(one('receipt-more')).toBeNull();
    click('undo');
    click('undo-confirm-yes');
    expect(undo).toHaveBeenCalledTimes(1);
  });

  it('says so when nothing changed, and folds a long list of files', () => {
    receipt({ cards: [step(1, { tool: 'fs.read' })] }, null);
    expect(words('receipt-changed')).toBe('No files changed.');
    expect(one('receipt-commands')).toBeNull();
    expect(one('receipt-time')).toBeNull();
    expect(one('receipt-folder')).toBeNull();
    clear();
    receipt({ cards: Array.from({ length: 7 }, (_, i) => step(i, { tool: 'fs.write', paths: [`/d${String(i)}/f`] })) });
    expect(words('receipt-more')).toContain('2 more');
    expect(all('receipt-file')).toHaveLength(7);
    expect(one('receipt-folder')).toBeNull();
  });

  it.each<[string, Partial<Card>]>([
    ['a command', { tool: 'proc.run' }],
    ['a command that failed', { tool: 'proc.shell', status: 'failed' }],
    ['a command still running', { tool: 'proc.restart', status: 'running' }],
    ['typing into a command', { tool: 'proc.write' }],
    ['a tool of a connected server', { tool: 'mcp.blender.render' }],
    ['a commit', { tool: 'git.commit' }],
    ["the folder's notes", { tool: 'notes.write' }],
    ['a tool this version does not know', { tool: 'fs.shred' }],
    ['a delete that failed part way, for all that is known', { tool: 'fs.delete', status: 'failed' }],
  ])('does not say that no file changed after %s', (_what, more) => {
    receipt({ cards: [step(1, more)] });
    expect(one('receipt-changed')).toBeNull();
    expect(one('receipt-time')).not.toBeNull();
    expect(changedNothing([step(1, more)], 0)).toBe(false);
  });

  it('says it where no step could have changed one, or none that could ran', () => {
    const quiet = [step(1, { tool: 'git.status' }), step(2, { tool: 'web.fetch' }), step(3, { tool: 'proc.run', status: 'denied' }), step(4, { tool: 'mcp.a.b', status: 'skipped' }), step(5, { tool: 'fs.write', status: 'undone' })];
    expect(changedNothing(quiet, 0)).toBe(true);
    receipt({ cards: quiet });
    expect(words('receipt-changed')).toBe('No files changed.');
  });

  it('says it counts only the steps kept here, and never that nothing changed, once earlier ones were dropped', () => {
    receipt({ cards: [step(9, { tool: 'fs.read' })], earlier: 8 });
    expect(one('receipt-changed')).toBeNull();
    expect(words('receipt-partial')).toBe("Counted from the steps kept here. The app's History has all of them.");
    clear();
    receipt({ cards: [step(9, { tool: 'fs.write', paths: ['/p/a'] })], earlier: 8 });
    expect(words('receipt-changed')).toBe('1 file or folder changed');
    expect(one('receipt-partial')).not.toBeNull();
  });

  it('comes before the steps, which open by themselves only when something went wrong', () => {
    const live = show(TaskPanel, { task: task({ state: 'done', cards: [step(1)], startedAt: 0, endedAt: 4000 }), connected: true, session: 'S', decide: noop, stop: noop, undo: noop });
    expect(one('receipt')).not.toBeNull();
    expect((one('all-steps') as HTMLDetailsElement).open).toBe(false);
    // The time is in the receipt, once.
    expect(words('receipt-time')).toBe('4 s');
    expect(one('task-elapsed')).toBeNull();
    expect(all('undo')).toHaveLength(1);
    live['task'] = task({ state: 'failed', cards: [step(1, { status: 'failed' })], startedAt: 0, updatedAt: 9000 });
    flushSync();
    expect((one('all-steps') as HTMLDetailsElement).open).toBe(true);
    expect(words('receipt-time')).toBe('9 s');
    // Only the steps of the list: nothing else to open.
    live['task'] = task({ state: 'done', cards: [step(1, { tool: 'todo.write' })], todo: [{ text: 'a', status: 'done' }] });
    flushSync();
    expect(one('all-steps')).toBeNull();
    expect(one('receipt')).not.toBeNull();
  });

  it('counts the time of a task that goes on, and none for one the app no longer has', async () => {
    vi.useFakeTimers();
    vi.setSystemTime(10_000);
    const live = show(TaskPanel, { task: task({ startedAt: 8000 }), connected: true, session: 'S', decide: noop, stop: noop, undo: noop });
    expect(words('task-elapsed')).toBe('2 s');
    await vi.advanceTimersByTimeAsync(3000);
    flushSync();
    expect(words('task-elapsed')).toBe('5 s');
    live['task'] = task({ startedAt: 8000, gone: true });
    flushSync();
    expect(one('task-elapsed')).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('notes when the task ended in the background', () => {
    const s = emptyState();
    applyTaskState(s, { v: 3, type: 'task_state', id: 'x', tab: 1, task: 't1', state: 'done' }, 500, 'S');
    expect(s.tasks['t1']?.endedAt).toBe(500);
  });

  it('says in the head what a pause says, once', () => {
    show(TaskPanel, { task: task({ state: 'paused', reason: 'Disk full.' }), connected: true, session: 'S', decide: noop, stop: noop, undo: noop, activity: { kind: 'paused', reason: 'Disk full.' } });
    expect(words('activity-text')).toBe('Disk full.');
    expect(one('task-reason')).toBeNull();
    clear();
    show(TaskPanel, { task: task({ state: 'paused', reason: 'Disk full.' }), connected: true, session: 'S', decide: noop, stop: noop, undo: noop, activity: { kind: 'paused', text: 'Press Continue.' } });
    expect(words('activity-text')).toBe('Press Continue.');
    expect(words('task-reason')).toBe('Disk full.');
  });

  it('says nothing more than the state where there is nothing more to say', () => {
    const live = show(TaskPanel, { task: task({ state: 'waiting_approval' }), connected: true, session: 'S', decide: noop, stop: noop, undo: noop, activity: { kind: 'approval' } });
    expect(one('activity')).toBeNull();
    live['activity'] = { kind: 'approval', text: 'Waiting for your answer in the app' };
    flushSync();
    expect(words('activity-text')).toBe('Waiting for your answer in the app');
    live['task'] = task();
    live['activity'] = { kind: 'running' };
    flushSync();
    expect(one('activity')).toBeNull();
  });
});

describe('a request says each fact once', () => {
  it.each<[string, Parameters<typeof call>[1], boolean]>([
    ['a folder made', { tool: 'fs.mkdir' }, false],
    ['a file copied', { tool: 'fs.copy' }, false],
    ['a file moved', { tool: 'fs.move' }, false],
    ['a delete', { tool: 'fs.delete' }, false],
    ['a write', { tool: 'fs.write' }, true],
    ['a commit', { tool: 'git.commit' }, true],
    ['a tool of a server', { tool: 'mcp.a.b' }, true],
    ['a copy that lists nothing', { tool: 'fs.copy', effects: [] }, true],
    ['a command whose line is shown', { tool: 'proc.run', command: { program: 'x', args: [], line: 'x', background: false, wait_secs: 1, at_limit: 'stop' } }, false],
    ['a restart', { tool: 'proc.restart', command: { program: 'x', args: [], line: 'x', background: true, wait_secs: 1, at_limit: 'stop' } }, true],
    ['a command without its line', { tool: 'proc.shell' }, true],
  ])('%s shows its summary: %s', (_what, more, said) => {
    expect(saysMore(call('a', more))).toBe(said);
  });
});

describe('what a chat may do, when it holds something back', () => {
  it.each<[ChatLimits, boolean]>([
    [{ access: 'full', plan: false, off: [] }, false],
    [{ access: 'full', plan: false, off: ['web'] }, true],
    [{ access: 'full', plan: true, off: [] }, true],
    [{ access: 'read_write', plan: false, off: [] }, true],
  ])('%o is shown: %s', (limits, said) => {
    show(ChatLimitsLine, { limits });
    expect(one('chat-limits') !== null).toBe(said);
  });
});

describe('small things', () => {
  it('shows a list the app gave a sentence for and no items', () => {
    show(CardItem, { card: card({ detail: { kind: 'list', text: 'Nothing matched.' } }) });
    expect(words('card-detail')).toBe('Nothing matched.');
  });

  it('says nothing under a request that can be undone and names no reason', () => {
    show(ApprovalView, { approval: { calls: [call('a', { reason: '' })], sent: {}, session: 'S' }, connected: true, decide: noop });
    expect(document.querySelector('.facts')).toBeNull();
  });
});
