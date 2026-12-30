// @vitest-environment jsdom
/**
 * A task in the side panel: the command it wants to run, the steps it made,
 * what the app says about it, and Stop and Undo. What a file, a command or a
 * server wrote is shown as it is, never as something the app said.
 */
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import CardItem from '../../src/ui/components/CardItem.svelte';
import CommandView from '../../src/ui/components/CommandView.svelte';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';
import { setLanguage } from '../../src/generated/i18n/tr.ts';
import { GONE_TEXT, withdrawnText } from '../../src/ui/lib/text.ts';
import { setPathStyle } from '../../src/ui/lib/visible.ts';
import { allowedByModeText } from '../../src/shared/approval-modes.ts';
import type { TaskView } from '../../src/shared/internal.ts';
import type { Card, CommandPreview } from '../../src/shared/protocol.ts';
import { all, clear, click, one, page, show, words } from './component-fake.svelte.ts';

afterEach(() => {
  clear();
  setLanguage('en', {});
});

const command = (more: Partial<CommandPreview> = {}): CommandPreview => ({ program: '/usr/bin/git', args: ['status'], line: 'git status', background: false, wait_secs: 30, at_limit: 'background', ...more });

function view(c: CommandPreview, folder: string | null = '/home/u/p') {
  show(CommandView, { command: c, folder });
  return { how: words('command-how'), head: words('approval-command'), labels: [...document.querySelectorAll('dt')].map((d) => d.textContent.trim()) };
}

describe('a command to be run', () => {
  it.each([
    [{}, 'It runs in the foreground. Galamay waits up to 30 s for it to end; after that it goes on in the background.'],
    [{ at_limit: 'stop' as const }, 'It runs in the foreground. Galamay waits up to 30 s for it to end; after that it is stopped.'],
    [{ background: true }, 'It runs in the background. Galamay waits 30 s before the AI hears from it.'],
    [{ background: true, limit_secs: 3600 }, 'It runs in the background. Galamay waits 30 s before the AI hears from it. It is stopped after 1 h 0 min if it is still running.'],
  ])('says how long it may run: %o', (more, how) => {
    expect(view(command(more)).how).toBe(how);
  });

  it('always warns that it is not held to the granted folders', () => {
    view(command());
    expect(words('command-warning')).toBe('Commands are not limited to your granted folders, can use the network, and cannot be undone by Galamay.');
  });

  it('shows the program, every argument by itself, the line and the folder', () => {
    const got = view(command({ args: ['log', '-n 1'] }));
    expect(got.head).toContain('Run a command.');
    expect(got.labels).toEqual(['Program', '2 arguments', 'Command line', 'In the folder']);
    expect(all('command-arg').map((a) => a.textContent)).toEqual(['log', '-n 1']);
    expect(words('command-program')).toBe('/usr/bin/git');
  });

  it('counts one argument as one, and says when there are none', () => {
    expect(view(command()).labels).toContain('1 argument');
    clear();
    const got = view(command({ args: [] }), null);
    expect(got.labels).toEqual(['Program', 'Arguments', 'Command line']);
    expect(got.head).toContain('None.');
    expect(one('command-folder')).toBeNull();
  });

  it('names the terminal a line runs in', () => {
    expect(view(command({ terminal: 'build' })).head).toContain('Run a line in the terminal build.');
  });

  it('shows text typed into a running program as text, and says how many lines it has', () => {
    const got = view(command({ input: 'p1', line: 'yes' }));
    expect(got.head).toContain('Type into a running command.');
    expect(got.how).toBe('The program p1 already runs. It gets this text as if you typed it.');
    expect(got.labels).toEqual(['Program', 'Text', 'In the folder']);
    expect(all('command-arg')).toEqual([]);
    clear();
    expect(view(command({ input: 'p1', line: 'yes\nno' })).labels).toContain('Text, 2 lines');
  });
});

const card = (more: Partial<Card> = {}): Card => ({ id: 't:1:a', call_id: 'a', tool: 'fs.read', summary: 'Read a.txt', status: 'done', reversible: false, ...more });
const draw = (c: Card, props: Record<string, unknown> = {}) => show(CardItem, { card: c, ...props });

describe('a step', () => {
  it('translates what the app says, never what a file, a command or a server gave', () => {
    setLanguage('de', { 'Done.': 'Fertig.' });
    const shown = (c: Partial<Card>): string => {
      draw(card(c));
      const text = one('card-detail')?.textContent ?? '';
      clear();
      return text;
    };
    // A file that was read, and the last output of a command, stay as they are.
    expect(shown({ detail: { kind: 'text', text: 'Done.' } })).toBe('Done.');
    expect(shown({ tool: 'proc.run', detail: { kind: 'text', text: 'Done.\nDone.' } })).toBe('Fertig.\nDone.');
    expect(shown({ tool: 'proc.shell', status: 'failed', detail: { kind: 'error', text: 'Done.\nDone.' } })).toBe('Fertig.\nDone.');
    expect(shown({ status: 'failed', detail: { kind: 'error', text: 'Done.' } })).toBe('Fertig.');
    expect(shown({ tool: 'mcp.x.y', status: 'failed', detail: { kind: 'error', text: 'Done.' } })).toBe('Done.');
    // The app's own sentence: about a change of a file, or about a call that did not run.
    expect(shown({ tool: 'fs.write', detail: { kind: 'text', text: 'Done.' } })).toBe('Fertig.');
    expect(shown({ status: 'blocked', detail: { kind: 'text', text: 'Done.' } })).toBe('Fertig.');
    expect(shown({ detail: { kind: 'list', text: 'Done.', items: ['Done.'] } })).toBe('Fertig.');
  });

  it('shows added and removed lines of a diff as such', () => {
    draw(card({ tool: 'fs.edit', detail: { kind: 'diff', text: '+new\n-old' } }));
    expect([...document.querySelectorAll('.diff > span')].map((s) => [s.className.split(' ')[0], s.textContent.trim()])).toEqual([
      ['diff-add', '+new'],
      ['diff-del', '-old'],
    ]);
    clear();
    draw(card({ detail: { kind: 'diff' } }));
    expect(one('card-detail')?.textContent.trim()).toBe('');
  });

  it('lists the items of a list, with or without a line above them', () => {
    draw(card({ tool: 'fs.list', detail: { kind: 'list', items: ['a', 'b'] } }));
    expect(one('card-detail')).toBeNull();
    expect(words('card-items')).toContain('a');
    expect(document.querySelectorAll('[data-testid="card-items"] li')).toHaveLength(2);
    clear();
    draw(card({ detail: { kind: 'list', text: 'Nothing found' } }));
    expect(document.querySelectorAll('[data-testid="card-items"] li')).toHaveLength(0);
  });

  it('shows an empty detail as empty, not as something else', () => {
    draw(card({ detail: { kind: 'text' } }));
    expect(one('card-detail')?.textContent).toBe('');
    clear();
    draw(card({ status: 'failed', detail: { kind: 'error' } }));
    expect(words('card-detail')).toBe('');
  });

  it('names the step it was skipped after, once', () => {
    const first = card({ status: 'denied', summary: 'Delete b', id: 't:1:x', call_id: 'x' });
    const skipped = card({ status: 'skipped', skipped_after: 'x', detail: { kind: 'error', text: 'Not run, because call x did not succeed.' } });
    draw(skipped, { cards: [first, skipped] });
    expect(words('card-skipped-after')).toBe('Not run, because an earlier call in this step was denied: Delete b');
    expect(one('card-detail')).toBeNull();
    clear();
    // Without the earlier step, its call id is all there is to name.
    draw(skipped);
    expect(words('card-skipped-after')).toContain('Its call id: x');
    clear();
    // Another error on a skipped step is not hidden.
    draw(card({ status: 'skipped', skipped_after: 'x', detail: { kind: 'error', text: 'The folder is gone.' } }));
    expect(words('card-detail')).toBe('The folder is gone.');
    clear();
    draw(card({ status: 'skipped', skipped_after: 'x', detail: { kind: 'error' } }));
    expect(one('card-detail')).not.toBeNull();
  });

  it('says once that it ran without asking', () => {
    draw(card({ allowed_by_mode: 'auto' }));
    expect(words('card-by-mode')).toBe(allowedByModeText('auto'));
    clear();
    draw(card({ allowed_by_mode: 'auto', detail: { kind: 'text', text: 'Allowed without asking: the approval mode is auto.' } }));
    expect(one('card-by-mode')).toBeNull();
  });

  it('shows the exact text exchanged only when asked, and hides it again', () => {
    draw(card({ raw: '{"tool":"fs.read"}' }));
    expect(one('card-raw')).toBeNull();
    const toggle = document.querySelector<HTMLButtonElement>('[aria-expanded]');
    expect(toggle?.textContent.trim()).toBe('View raw');
    toggle?.click();
    flushSync();
    expect(toggle?.textContent.trim()).toBe('Hide raw');
    expect(toggle?.getAttribute('aria-expanded')).toBe('true');
    expect(one('card-raw')?.textContent).toContain('{"tool":"fs.read"}');
    toggle?.click();
    flushSync();
    expect(one('card-raw')).toBeNull();
  });

  it('shows the paths of the task only where the step names none of its own', () => {
    const rows: Array<[Partial<Card>, string]> = [
      [{}, 'task'],
      [{ paths: [] }, 'task'],
      [{ paths: ['a/b'] }, 'card'],
    ];
    for (const [more, from] of rows) {
      draw(card({ ...more }), { paths: ['c/d'] });
      expect(one('card')?.dataset['pathsFrom']).toBe(from);
      clear();
    }
  });

  it('offers Stop only for a running tool of a connected server', () => {
    const stop = vi.fn();
    draw(card({ tool: 'mcp.x.y', status: 'running' }), { stopCall: stop });
    click('stop-call');
    expect(stop).toHaveBeenCalledTimes(1);
    for (const c of [card({ tool: 'mcp.x.y', status: 'done' }), card({ tool: 'proc.run', status: 'running' })]) {
      clear();
      draw(c, { stopCall: stop });
      expect(one('stop-call')).toBeNull();
    }
    clear();
    draw(card({ tool: 'mcp.x.y', status: 'running' }));
    expect(one('stop-call')).toBeNull();
  });
});

const task = (more: Partial<TaskView> = {}): TaskView => ({ task: 't', tab: 1, state: 'running', reason: null, cards: [], approval: null, undo: null, error: null, updatedAt: 0, session: 'S', ...more });

function panel(t: TaskView, more: Record<string, unknown> = {}) {
  const calls = { stop: vi.fn(), undo: vi.fn(), decide: vi.fn(), stopCall: vi.fn() };
  const props = show(TaskPanel, { task: t, connected: true, session: 'S', ...calls, ...more });
  return { ...calls, props };
}

const stateOf = (): string | undefined => one('task')?.dataset['state'];

describe('a task', () => {
  it('that runs can be stopped, and has no steps to show yet', () => {
    const p = panel(task());
    expect(words('task-state')).toBe('Running');
    expect(page()).toContain('No steps yet.');
    expect(one('undo')).toBeNull();
    click('stop');
    expect(p.stop).toHaveBeenCalledTimes(1);
  });

  it('stops one running call of a server by its own id, and only while the task runs', () => {
    const running = card({ tool: 'mcp.x.y', status: 'running', call_id: 'k9', id: 't:1:k9' });
    const p = panel(task({ cards: [running] }));
    click('stop-call');
    expect(p.stopCall).toHaveBeenCalledWith('k9');
    p.props.task = task({ state: 'done', cards: [running] });
    flushSync();
    expect(one('stop-call')).toBeNull();
    expect(one('stop')).toBeNull();
  });

  it('that has ended offers Undo, which asks first', () => {
    const p = panel(task({ state: 'done', cards: [card({ tool: 'fs.move', reversible: true })] }));
    expect(one('stop')).toBeNull();
    click('undo');
    expect(p.undo).not.toHaveBeenCalled();
    expect(words('undo-confirm')).toContain('Undo the change this task made?');
    click('undo-confirm-yes');
    expect(p.undo).toHaveBeenCalledTimes(1);
  });

  it('the app no longer has can be neither stopped nor undone, and says why', () => {
    panel(task({ gone: true, state: 'done', cards: [card({ reversible: true })] }));
    expect(stateOf()).toBe('gone');
    expect(words('task-state')).toBe(GONE_TEXT);
    expect(words('task-gone')).toContain('Nothing of it runs now.');
    expect(one('stop')).toBeNull();
    expect(one('undo')).toBeNull();
  });

  it('with no state yet claims none', () => {
    panel(task({ state: null }));
    expect(stateOf()).toBe('');
  });

  it('from before a reconnection says it is being checked, or why it cannot be', () => {
    const p = panel(task({ session: 'old' }));
    expect(words('task-checking')).toBe('Checking with the Galamay app whether this task is still open.');
    p.props.connected = false;
    flushSync();
    expect(words('task-checking')).toBe('The Galamay app is not connected. Whether this task is still open is checked once it is back.');
  });

  it('shows a withdrawn request, the reason and an error', () => {
    panel(task({ state: 'stopped', withdrawn: 'ended', reason: 'You stopped it', error: 'It broke', errorCode: 'internal' }));
    expect(words('approval-withdrawn')).toContain(withdrawnText('ended'));
    expect(words('task-reason')).toBe('You stopped it');
    expect(words('task-error')).toContain('It broke');
  });

  it('shows an undo under way, and no second one can be started', () => {
    panel(task({ state: 'done', cards: [card({ reversible: true })], undo: { pending: true } }));
    expect(words('undo-report')).toBe('Undoing the changes of this task.');
    expect((one('undo') as HTMLButtonElement).disabled).toBe(true);
  });

  it('says what an undo put back and what it could not', () => {
    const p = panel(task({ state: 'done', undo: { pending: false } }));
    expect(words('undo-restored')).toBe('Restored 0 changes.');
    expect(one('undo-failed')).toBeNull();
    p.props.task = task({ state: 'done', undo: { pending: false, restored: 1, failed: [{ step: 2, path: 'a/b', reason: 'Changed since' }] } });
    flushSync();
    expect(words('undo-restored')).toBe('Restored 1 change.');
    expect(page()).toContain('Could not undo 1 change:');
    expect(words('undo-failed')).toContain('Step 2');
    expect(words('undo-failed')).toContain('Changed since');
    expect(one('undo-more-failed')).toBeNull();
    expect(one('undo-kept')).toBeNull();
    p.props.task = task({ state: 'done', undo: { pending: false, restored: 1, failed: [{ step: 3, path: 'a', reason: 'r', kept: true }] } });
    flushSync();
    expect(words('undo-kept')).toBe('What commands and other programs did stays.');
    expect(one('undo-failed')).toBeNull();
    p.props.task = task({ state: 'done', undo: { pending: false, restored: 0, failed: [{ step: 2, path: 'a', reason: 'r' }], moreFailed: 4 } });
    flushSync();
    expect(page()).toContain('Could not undo 5 changes:');
    expect(words('undo-more-failed')).toBe('and 4 more changes could not be undone. The Galamay app lists them all.');
  });

  it('says how many earlier steps are only in the app', () => {
    panel(task({ cards: [card()], earlier: 3 }));
    expect(words('earlier-steps')).toBe("3 earlier steps are in the app's History, not here.");
    expect(all('card')).toHaveLength(1);
  });

  it('names the paths in its steps as the system writes them, also after the task changed', () => {
    setPathStyle('windows');
    const step = card({ summary: 'Read c/d' });
    const p = panel(task({ cards: [step], paths: ['c/d'] }));
    expect(words('card-summary')).toBe('Read c\\d');
    for (const paths of [['c/d'], ['c/d', 'e/f']]) {
      p.props.task = task({ cards: [step], paths, updatedAt: paths.length });
      flushSync();
      expect(words('card-summary')).toBe('Read c\\d');
    }
    setPathStyle('posix');
  });

  it('shows the open request under the task, named with the paths it has', () => {
    const call = { call_id: 'a', tool: 'fs.write', summary: 'Write', risk: 'write' as const, reversible: true, reason: 'r', effects: [{ op: 'write' as const, path: 'a/b.txt' }], preview: 'p'.repeat(43) };
    panel(task({ state: 'waiting_approval', approval: { calls: [call], sent: {} }, paths: ['c/d'] }));
    expect(one('approval')).not.toBeNull();
  });
});
