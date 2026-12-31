// @vitest-environment jsdom
/**
 * The approval request as the user meets it: what each change will do is
 * there to read, the buttons stay locked until it was on screen, and each
 * press sends exactly the calls shown, with their own previews.
 */
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ApprovalView from '../../src/ui/components/ApprovalView.svelte';
import { APP_ONLY_WORDS } from '../../src/ui/lib/text.ts';
import { ARM_DELAY_MS } from '../../src/ui/lib/seen.ts';
import type { ApprovalView as Request } from '../../src/shared/internal.ts';
import type { CallPreview } from '../../src/shared/protocol.ts';
import { all, button, clear, click, one, page, pointer, send, show, words } from './component-fake.svelte.ts';

/** Every watched end of a list, so a test decides when it comes into view. */
let watched: Array<() => void> = [];

beforeEach(() => {
  vi.useFakeTimers();
  watched = [];
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      constructor(private readonly tell: (e: Array<{ isIntersecting: boolean }>) => void) {}
      observe(): void {
        watched.push(() => this.tell([{ isIntersecting: true }]));
      }
      disconnect(): void {
        return;
      }
    },
  );
});

afterEach(() => {
  clear();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function wait(ms: number): void {
  vi.advanceTimersByTime(ms);
  flushSync();
}

/** The user scrolled past the end of these calls (all when none is named), and a moment passed. */
function read(...which: number[]): void {
  for (const i of which.length > 0 ? which : watched.keys()) watched[i]?.();
  wait(ARM_DELAY_MS);
}

const write = (id: string, more: Partial<CallPreview> = {}): CallPreview => ({
  call_id: id,
  tool: 'fs.write',
  summary: `Write ${id}.txt`,
  risk: 'write',
  reversible: true,
  reason: 'You ask before writes',
  effects: [{ op: 'write', path: `/home/u/${id}.txt` }],
  preview: id.repeat(43).slice(0, 43),
  ...more,
});
const remove = (id: string): CallPreview => write(id, { tool: 'fs.delete', risk: 'delete', reversible: false, effects: [{ op: 'delete', path: `/home/u/${id}` }] });
const mkdir = (id: string, more: Partial<CallPreview> = {}): CallPreview => write(id, { tool: 'fs.mkdir', effects: [{ op: 'mkdir', path: `/home/u/${id}` }], ...more });

function request(calls: CallPreview[], extra: Partial<Request> = {}, props: { connected?: boolean; checking?: boolean } = {}) {
  const decide = vi.fn();
  const live = show(ApprovalView, { approval: { calls, sent: {}, ...extra }, connected: true, decide, ...props });
  return { decide, live };
}

const locked = (id: string): boolean[] => all(id).map((b) => (b as HTMLButtonElement).disabled);

/** Holds a press-and-hold button for its whole time. */
function hold(id: string, index = 0): void {
  send(button(id, index), pointer('pointerdown'));
  wait(600);
}

describe('before the change was read', () => {
  it('both buttons are locked, say why, and a press sends nothing', () => {
    const { decide } = request([write('a')]);
    expect(locked('allow-call')).toEqual([true]);
    expect(locked('deny-call')).toEqual([true]);
    expect(words('locked-hint')).toBe('Read what will change first.');
    wait(60_000);
    click('allow-call');
    click('deny-call');
    expect(decide).not.toHaveBeenCalled();
  });

  it('they open a moment after the end of the list came into view, not before', () => {
    const { decide } = request([write('a')]);
    watched[0]?.();
    wait(ARM_DELAY_MS - 1);
    expect(locked('allow-call')).toEqual([true]);
    wait(1);
    expect(locked('allow-call')).toEqual([false]);
    expect(one('locked-hint')).toBeNull();
    click('allow-call');
    expect(decide).toHaveBeenLastCalledWith([write('a')], true, 'once');
    click('deny-call');
    expect(decide).toHaveBeenLastCalledWith([write('a')], false, 'once');
  });

  it('"Allow all" waits until every change was read', () => {
    const { decide } = request([write('a'), write('b')]);
    read(0);
    expect(locked('allow-call')).toEqual([false, true]);
    expect(locked('allow-all')).toEqual([true]);
    expect(locked('deny-all')).toEqual([true]);
    expect(words('locked-hint-all')).toBe('Scroll through every change to unlock these buttons.');
    read(1);
    expect(one('locked-hint-all')).toBeNull();
    click('allow-all');
    expect(decide).toHaveBeenLastCalledWith([write('a'), write('b')], true, 'once');
    click('deny-all');
    expect(decide).toHaveBeenLastCalledWith([write('a'), write('b')], false, 'once');
  });

  it('a call sent again showing something else is locked again', () => {
    const { live } = request([write('a')]);
    read();
    expect(locked('allow-call')).toEqual([false]);
    live.approval = { calls: [write('a', { summary: 'Write something else', preview: 'z'.repeat(43) })], sent: {} };
    flushSync();
    expect(locked('allow-call')).toEqual([true]);
  });
});

describe('a request that cannot be answered', () => {
  it('without the app: says so and stays locked, however long it was read', () => {
    const { decide } = request([write('a'), write('b')], {}, { connected: false });
    read();
    expect(words('approval-offline')).toContain('The Galamay app is not connected.');
    expect([...locked('allow-call'), ...locked('allow-all'), ...locked('deny-call'), ...locked('deny-all')]).not.toContain(false);
    expect(one('locked-hint')).toBeNull();
    expect(one('locked-hint-all')).toBeNull();
    click('allow-call');
    expect(decide).not.toHaveBeenCalled();
  });

  it('from before a reconnection: locked until the app confirms it', () => {
    const { live } = request([write('a')], {}, { checking: true });
    read();
    expect(words('approval-checking')).toContain('Checking with the Galamay app whether this request is still open.');
    expect(one('approval')?.getAttribute('aria-busy')).toBe('true');
    expect(locked('allow-call')).toEqual([true]);
    live.checking = false;
    flushSync();
    expect(one('approval-checking')).toBeNull();
    // The line above is gone and the button moved up: not for a press already on its way.
    expect(locked('allow-call')).toEqual([true]);
    vi.advanceTimersByTime(ARM_DELAY_MS);
    flushSync();
    expect(locked('allow-call')).toEqual([false]);
  });
});

describe('deletes', () => {
  it('a click does not delete; holding does, for this time only', () => {
    const { decide } = request([remove('a')]);
    read();
    expect(one('remember-task')).toBeNull();
    click('allow-call');
    expect(decide).not.toHaveBeenCalled();
    expect(words('allow-call')).toBe('Hold to delete');
    hold('allow-call');
    expect(decide).toHaveBeenCalledWith([remove('a')], true, 'once');
  });

  it('cannot be held before it was read', () => {
    const { decide } = request([remove('a')]);
    hold('allow-call');
    expect(decide).not.toHaveBeenCalled();
  });

  it('make "Allow all" a button to hold, over the whole set', () => {
    const { decide } = request([write('a'), remove('b')]);
    read();
    expect(words('allow-all')).toBe('Hold to allow all 2 changes');
    expect(words('deny-all')).toBe('Deny all 2');
    click('allow-all');
    expect(decide).not.toHaveBeenCalled();
    hold('allow-all');
    expect(decide).toHaveBeenCalledWith([write('a'), remove('b')], true, 'once');
  });
});

describe('"also allow for this task"', () => {
  it('is off unless ticked, and then goes with each answer that allows', () => {
    const { decide } = request([write('a'), write('b')]);
    read();
    const box = one('remember-task') as HTMLInputElement;
    expect(box.checked).toBe(false);
    box.click();
    flushSync();
    click('allow-call');
    expect(decide).toHaveBeenLastCalledWith([write('a')], true, 'task');
    click('allow-all');
    expect(decide).toHaveBeenLastCalledWith([write('a'), write('b')], true, 'task');
    // A denial is never remembered.
    click('deny-call');
    expect(decide).toHaveBeenLastCalledWith([write('a')], false, 'once');
  });

  it('counts no more once the request holds something that must be asked each time', () => {
    const { decide, live } = request([write('a')]);
    (one('remember-task') as HTMLInputElement).click();
    flushSync();
    live.approval = { calls: [write('a'), remove('b')], sent: {} };
    flushSync();
    read();
    expect(one('remember-task')).toBeNull();
    click('allow-call');
    expect(decide).toHaveBeenLastCalledWith([write('a')], true, 'once');
  });
});

describe('answers already given, and parts still coming', () => {
  it('shows what was sent in place of the buttons, and the batch answers only the rest', () => {
    const { decide } = request([write('a'), write('b'), write('c')], { sent: { a: 'allow' } });
    read();
    expect(words('call-sent')).toBe('You allowed this. Waiting for the Galamay app to confirm.');
    expect(all('allow-call')).toHaveLength(2);
    click('allow-all');
    expect(decide).toHaveBeenCalledWith([write('b'), write('c')], true, 'once');
  });

  it('offers no batch button when one call is left', () => {
    request([write('a'), write('b')], { sent: { a: 'deny' } });
    expect(one('allow-all')).toBeNull();
    expect(one('deny-all')).toBeNull();
  });

  it.each([
    [[write('a'), write('b')], 'Allow the 2 changes shown so far'],
    [[write('a'), remove('b')], 'Hold to allow the 2 changes shown so far'],
  ])('says that the batch buttons answer only what is shown', (calls, label) => {
    request(calls, { parts: { of: 2, got: [1] } });
    expect(words('approval-parts')).toContain('1 of 2 parts have arrived.');
    expect(words('allow-all')).toBe(label);
    expect(words('deny-all')).toBe('Deny the 2 shown so far');
  });
});

describe('a call only the app may allow', () => {
  it('has no way to allow it here, alone or with the others; denying stays', () => {
    const shot = write('s', { tool: 'screen.capture', risk: 'external', reversible: false, effects: [{ op: 'call', path: 'Galamay/screen.capture' }] });
    const { decide } = request([write('a'), shot]);
    read();
    expect(all('allow-call')).toHaveLength(1);
    expect(words('app-only-note')).toBe(APP_ONLY_WORDS);
    expect(words('app-only-batch')).toBe(APP_ONLY_WORDS);
    expect(one('allow-all')).toBeNull();
    click('deny-all');
    expect(decide).toHaveBeenCalledWith([write('a'), shot], false, 'once');
  });
});

describe('what each call shows', () => {
  it('warns under Deny how many later changes a denial stops too', () => {
    request([write('a'), write('b'), write('c')]);
    expect(all('deny-cascade').map((e) => e.dataset['after'])).toEqual(['2', '1']);
  });

  it('shows every simple change as one row once there are a few, with the shared reason once', () => {
    request([mkdir('a'), mkdir('b'), mkdir('c', { reason: 'It is outside your folders' })]);
    expect(words('rows-note')).toContain('Each of them makes a folder');
    expect(words('rows-note')).toContain('You ask before writes');
    expect(one('approval-summary')).toBeNull();
    expect(all('effect-path').length).toBe(3);
    expect(all('row-reason').map((e) => e.textContent.trim())).toEqual(['It is outside your folders']);
  });

  it('says it of the rows only when another change is not simple', () => {
    request([mkdir('a'), mkdir('b'), mkdir('c'), remove('d')]);
    expect(words('rows-note')).toContain('Each change shown in one row');
    // A delete says nothing its list of what will change does not: no summary above it.
    expect(all('approval-summary')).toHaveLength(0);
  });

  it('shows the whole command with the folder it runs in', () => {
    const command = { program: '/bin/ls', args: [], line: 'ls -l', background: false, wait_secs: 5, at_limit: 'stop' as const };
    request([write('a', { tool: 'proc.run', risk: 'run', reversible: false, effects: [{ op: 'run', path: '/home/u/project' }], command })]);
    expect(words('command-folder')).toContain('/home/u/project');
    expect(words('command-line')).toBe('ls -l');
    expect(one('approval-effects')).toBeNull();
  });

  it('names no folder for a command without one', () => {
    const command = { program: '/bin/ls', args: [], line: 'ls', background: false, wait_secs: 5, at_limit: 'stop' as const };
    request([write('a', { tool: 'proc.run', risk: 'run', effects: [], command })]);
    expect(one('command-folder')).toBeNull();
  });

  it('shows what a tool of a server is sent, and whose words the warning about it are', () => {
    const external = { server: 'Mail', tool: 'send', arguments: '{"to":"them"}', complete: true, read_only: false, destructive: true };
    request([write('a', { tool: 'mcp.mail.send', risk: 'external', effects: [{ op: 'call', path: 'Mail/send' }], external })]);
    expect(words('external-arguments')).toBe('{"to":"them"}');
    expect(words('external-hint')).toContain("The server's words, not Galamay's:");
    expect(one('approval-effects')).toBeNull();
  });

  it('says so when the app listed no path, and still shows what is in the folder it spoke of', () => {
    const contents = { files: 2, folders: 0, bytes: 10, sample: ['x', 'y'], more: 0, complete: true };
    request([write('a', { effects: [], contents })]);
    expect(page()).toContain('The app did not list the paths for this request.');
    expect(words('contents-counts')).toContain('2 files');
  });

  it('shows what is in a folder under the path that is deleted, not under another', () => {
    const contents = { files: 1, folders: 0, bytes: 1, sample: ['x'], more: 0, complete: true };
    request([write('a', { risk: 'delete', contents, effects: [{ op: 'mkdir', path: '/home/u/new' }, { op: 'delete', path: '/home/u/old' }] })]);
    const effects = all('approval-effect');
    expect(effects.map((e) => e.querySelector('[data-testid="approval-contents"]') !== null)).toEqual([false, true]);
    expect(words('approval-effects')).toContain('1 file');
  });

  it('shows the text to be written, under the one path or after several', () => {
    const content = { kind: 'new' as const, lines: [{ op: 'add' as const, new: 1, text: 'hello' }], added: 1, removed: 0, complete: true };
    request([write('a', { content }), write('b', { content, effects: [{ op: 'overwrite', path: '/home/x/1' }, { op: 'overwrite', path: '/home/x/2' }], risk: 'overwrite' })]);
    const [first, second] = all('approval-call');
    expect(first?.querySelector('[data-testid="approval-effect"] [data-testid="approval-content"]')).not.toBeNull();
    expect(second?.querySelectorAll('[data-testid="approval-content"]')).toHaveLength(1);
    expect(second?.querySelector('[data-testid="approval-effect"] [data-testid="approval-content"]')).toBeNull();
    expect(second?.textContent).toContain('What will change (2 items)');
  });
});
