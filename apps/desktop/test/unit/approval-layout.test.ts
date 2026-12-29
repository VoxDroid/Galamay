// A request on Approvals: what and where first, the summary only where it
// alone names something, why it asks behind one press, the command line once,
// one box to not be asked again, what a denial skips, where the focus goes
// after an answer and what a screen reader hears.
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import { ARM_DELAY_MS, effectsSayAll, skippedByDenying } from '../../src/lib/approval.ts';
import { asksFirst } from '../../src/lib/modes.ts';
import { todoLook } from '../../src/lib/text.ts';
import type { AppState } from '../../src/lib/state.svelte.ts';
import type { CallPreview, PendingApproval } from '../../src/lib/types.ts';
import { showAll } from './setup.ts';
import { allByTestId, approval, byTestId, click, preview, render, settle, snapshot, started, status, type FakeBackend } from './helpers.ts';

const TASK = 't1';
const words = (el: Element): string => el.textContent.replace(/\s+/g, ' ').trim();
const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

const made = (id: string): CallPreview => preview({ call_id: id, tool: 'fs.mkdir', summary: `Create folder ${id}`, effects: [{ op: 'mkdir', path: `C:/w/${id}` }] });
const removed = (id: string): CallPreview => preview({ call_id: id, tool: 'fs.delete', risk: 'delete', summary: `Delete ${id}`, effects: [{ op: 'delete', path: `C:/w/${id}` }] });
const searched = preview({ call_id: 's', tool: 'web.search', risk: 'external', reversible: false, summary: 'Search for tea', effects: [{ op: 'call', from: 'galamay.web/search' }] });

beforeEach(() => vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] }));
afterEach(() => vi.useRealTimers());

function readAndWait(): void {
  showAll();
  flushSync();
  vi.advanceTimersByTime(ARM_DELAY_MS + 10);
  flushSync();
}

async function page(approvals: PendingApproval[], mode: 'manual' | 'bypass' = 'manual') {
  const s = await started(snapshot({ approvals, status: status({ mode }) }));
  const shown = render(ApprovalsScreen, { app: s.app });
  await settle();
  return { ...s, ...shown };
}

/** The engine now lists these. */
async function now(s: { app: AppState; backend: FakeBackend }, approvals: PendingApproval[]): Promise<void> {
  s.backend.approvals.mockResolvedValue(approvals);
  s.app.invalidate('approvals');
  await s.app.flush();
  flushSync();
}

const card = (t: ParentNode, id: string): HTMLElement => t.querySelector(`[data-call="${id}"]`) as HTMLElement;

describe('What a request says', () => {
  it('leaves the summary out where the effects say all of it', () => {
    const content = { kind: 'new' as const, added: 1, removed: 0, complete: true, lines: [{ op: 'add' as const, new: 1, text: 'a' }] };
    const write = preview({ tool: 'fs.write', effects: [{ op: 'write', path: '/w/a' }] });
    expect([made('a'), removed('b'), preview(), preview({ tool: 'fs.copy' }), { ...write, content }].map(effectsSayAll)).toEqual([true, true, true, true, true]);
    const short = [{ ...write, content: { ...content, complete: false } }, { ...write, content: { ...content, lines: [] } }];
    expect([write, ...short, preview({ tool: 'git.commit' }), preview({ tool: 'fs.replace' }), preview({ tool: 'fs.delete', effects: [] })].map(effectsSayAll)).toEqual([false, false, false, false, false, false]);
  });

  it('keeps the summary of a commit, which alone names its message', async () => {
    const commit = preview({ tool: 'git.commit', reversible: false, summary: 'Commit 1 file with the message "Fix"' });
    const { target } = await page([approval(TASK, [commit])]);
    expect(words(byTestId(target, 'approval-summary'))).toBe('Commit 1 file with the message "Fix"');
    expect(words(byTestId(target, 'cannot-undo'))).toBe('Cannot be undone');
  });

  it('names a card by its summary where it is not written out, and keeps why behind one press', async () => {
    const { target } = await page([approval(TASK, [preview()])]);
    expect(absent(target, 'approval-summary')).toBe(true);
    expect(absent(target, 'cannot-undo')).toBe(true);
    expect(byTestId(target, 'approval-call').getAttribute('aria-label')).toContain('Move report.pdf to');
    const why = byTestId<HTMLDetailsElement>(target, 'why');
    expect(why.open).toBe(false);
    expect(words(why)).toContain('Why it asks Moving a file changes your folders.');
  });

  it('opens why where the mode should have asked nothing', async () => {
    const { target } = await page([approval(TASK, [preview()])], 'bypass');
    expect(byTestId<HTMLDetailsElement>(target, 'why').open).toBe(true);
  });

  it('shows the line of a command once, with the program and arguments folded', async () => {
    const run = preview({
      tool: 'proc.run',
      risk: 'run',
      reversible: false,
      summary: 'Run npm test',
      effects: [{ op: 'run', path: 'C:/w' }],
      command: { program: '/bin/npm', args: ['test'], line: 'npm test', background: false, wait_secs: 90, at_limit: 'stop' },
    });
    const { target } = await page([approval(TASK, [run])]);
    const shown = byTestId(target, 'command-call');
    expect(words(shown).split('npm test')).toHaveLength(2);
    const details = byTestId<HTMLDetailsElement>(shown, 'command-details');
    expect(details.open).toBe(false);
    expect(words(byTestId(details, 'command-how'))).toContain('waits up to 90 seconds');
    expect(details.contains(byTestId(shown, 'command-warning'))).toBe(false);
    // A command says it cannot be undone in that sentence, not once more.
    expect(absent(target, 'cannot-undo')).toBe(true);
    expect(absent(target, 'approval-summary')).toBe(true);
  });

  it('says of a command without arguments that it has none', async () => {
    const run = preview({ tool: 'proc.run', risk: 'run', reversible: false, command: { program: '/bin/true', args: [], line: 'true', background: false, wait_secs: 90, at_limit: 'background' } });
    const { target } = await page([approval(TASK, [run])]);
    expect(words(byTestId(target, 'command-details'))).toContain('Arguments None');
  });
});

describe('The head of a request', () => {
  it.each([
    ['full', false, null],
    ['full', true, 'Access in this chat Full, plan mode on'],
    ['read_write', false, 'Access in this chat Read and write'],
  ] as const)('names the access only where it narrows something: %s, plan %s', async (access, plan, line) => {
    const { target } = await page([{ ...approval(TASK, [made('a')]), access, plan }]);
    if (line === null) expect(absent(target, 'approval-access')).toBe(true);
    else expect(words(byTestId(target, 'approval-access'))).toBe(line);
  });
});

describe('What denying a change skips', () => {
  it('counts the changes listed after it, and nothing for a read', () => {
    const calls = [made('a'), searched, made('b'), removed('c')];
    expect(calls.map((_, i) => skippedByDenying(calls, i))).toEqual([2, 0, 1, 0]);
    expect(skippedByDenying(calls, 9)).toBe(0);
  });

  it('says it on the button', async () => {
    const { target } = await page([approval(TASK, [removed('a'), removed('b'), removed('c')])]);
    expect(allByTestId(target, 'deny').map(words)).toEqual(['Deny, skips 2 later steps', 'Deny, skips 1 later step', 'Deny']);
  });
});

describe('Not being asked again', () => {
  const calls = [made('a'), removed('b')];

  it('is one box for a request with several calls, and remembers only what creates something', async () => {
    const s = await page([approval(TASK, calls)]);
    expect(absent(s.target, 'remember-task')).toBe(true);
    readAndWait();
    click(byTestId(s.target, 'remember-all'));
    byTestId(s.target, 'allow-all').dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0 }));
    await vi.advanceTimersByTimeAsync(5_000);
    await settle();
    expect(s.backend.decide.mock.calls.map(([d]) => [d.calls.map((c) => c.call_id), d.remember])).toEqual([
      [['b'], 'once'],
      [['a'], 'task'],
    ]);
  });

  it('goes with the card pressed where it creates something, and never with a delete', async () => {
    const s = await page([approval(TASK, [made('a'), removed('b')])]);
    readAndWait();
    click(byTestId(s.target, 'remember-all'));
    click(byTestId(card(s.target, 'a'), 'allow'));
    await settle();
    expect(s.backend.decide).toHaveBeenLastCalledWith(expect.objectContaining({ remember: 'task' }));
    click(byTestId(card(s.target, 'b'), 'deny'));
    await settle();
    expect(s.backend.decide).toHaveBeenLastCalledWith(expect.objectContaining({ remember: 'once' }));
  });

  it('can be unticked, and is unticked when a call that was not there joins', async () => {
    const s = await page([approval(TASK, [made('a'), made('b')])]);
    readAndWait();
    const box = (): HTMLInputElement => byTestId<HTMLInputElement>(s.target, 'remember-all');
    click(box());
    click(box());
    expect(box().checked).toBe(false);
    click(box());
    await now(s, [approval(TASK, [made('a'), made('b'), made('c')])]);
    expect(box().checked).toBe(false);
  });
});

describe('After an answer', () => {
  const calls = [removed('a'), removed('b')];

  async function deny(s: Awaited<ReturnType<typeof page>>, id: string, left: PendingApproval[]): Promise<void> {
    s.backend.approvals.mockResolvedValue(left);
    click(byTestId(card(s.target, id), 'deny'));
    await vi.advanceTimersByTimeAsync(100);
    await settle();
  }

  it('the focus goes to the next card, then to the one that is left, then to the heading', async () => {
    const s = await page([approval(TASK, [...calls, removed('c')])]);
    readAndWait();
    await deny(s, 'b', [approval(TASK, [removed('a'), removed('c')])]);
    expect(document.activeElement).toBe(card(s.target, 'c'));
    readAndWait();
    await deny(s, 'c', [approval(TASK, [removed('a')])]);
    expect(document.activeElement).toBe(card(s.target, 'a'));
    readAndWait();
    await deny(s, 'a', []);
    expect(document.activeElement).toBe(s.target.querySelector('h1'));
  });

  it('the focus goes to the next request after all of one were answered', async () => {
    const other = approval('t2', [removed('z')]);
    const s = await page([approval(TASK, calls), other]);
    readAndWait();
    s.backend.approvals.mockResolvedValue([other]);
    click(byTestId(s.target, 'deny-all'));
    await vi.advanceTimersByTimeAsync(100);
    await settle();
    expect(document.activeElement).toBe(card(s.target, 'z'));
  });

  it('the focus stays where it is when the answer was not taken', async () => {
    const s = await page([approval(TASK, calls)]);
    readAndWait();
    s.backend.decide.mockRejectedValueOnce({ code: 'failed', message: 'Not sent.' });
    click(byTestId(s.target, 'deny-all'));
    await settle();
    expect(document.activeElement).toBe(document.body);
  });
});

describe('A screen reader', () => {
  it('hears of a request that comes in, and nothing as they are answered', async () => {
    const s = await page([approval(TASK, [removed('a')])]);
    const news = byTestId(s.target, 'approval-news');
    expect(news.getAttribute('aria-live')).toBe('polite');
    expect(words(news)).toBe('');
    await now(s, [approval(TASK, [removed('a'), removed('b')])]);
    expect(words(news)).toBe('2 requests are waiting.');
    await now(s, [approval(TASK, [removed('a')])]);
    expect(words(news)).toBe('');
    await now(s, [approval(TASK, [removed('a')]), approval('t2', [removed('z')])]);
    expect(words(news)).toBe('2 requests are waiting.');
  });
});

describe('The words beside these', () => {
  it('asks before a raise only while changes wait', () => {
    expect([asksFirst('manual', 'bypass', 0), asksFirst('manual', 'auto', 1), asksFirst('manual', 'accept_edits', 1), asksFirst('bypass', 'manual', 3), asksFirst('auto', 'auto', 1)]).toEqual([
      false,
      true,
      true,
      false,
      false,
    ]);
  });

  it("says the state of an item of the AI's list in the chosen language's words", () => {
    expect([todoLook('doing').word, todoLook('done').word, todoLook('todo').word]).toEqual(['in progress', 'done', 'to do']);
  });
});
