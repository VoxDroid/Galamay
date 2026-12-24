// @vitest-environment jsdom
/**
 * Approvals in the whole side panel: a press that was meant for something
 * else never allows a change, what goes to the app is exactly what is on
 * screen, and nothing in a request can hide from the user or reorder what
 * they read.
 */
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../src/ui/sidepanel/App.svelte';
import { ARM_DELAY_MS } from '../../src/ui/lib/seen.ts';
import { setPathStyle } from '../../src/ui/lib/visible.ts';
import { APP_ONLY_WORDS } from '../../src/ui/lib/text.ts';
import type { PanelToBg, Snapshot, TaskView } from '../../src/shared/internal.ts';
import type { CallPreview } from '../../src/shared/protocol.ts';
import { all, button, click, key, one, page, pointer, send, words } from './component-fake.svelte.ts';
import { call, panelBrowser, remove, settle, snapshot, tab, waiting, type PanelBrowser } from './panel-world.ts';

let shown: ReturnType<typeof mount> | null = null;
/** Every end of a list the panel watches, so a test decides when it comes into view. */
let watched: Array<{ node: Element; tell: () => void }> = [];

beforeEach(() => {
  vi.useFakeTimers();
  watched = [];
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      constructor(private readonly tell: (e: Array<{ isIntersecting: boolean }>) => void) {}
      observe(node: Element): void {
        watched.push({ node, tell: () => this.tell([{ isIntersecting: true }]) });
      }
      disconnect(): void {
        return;
      }
    },
  );
});

afterEach(() => {
  if (shown) void unmount(shown);
  shown = null;
  flushSync();
  document.body.replaceChildren();
  setPathStyle('posix');
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function panel(tasks: TaskView[], more: Partial<Snapshot> = {}): Promise<PanelBrowser> {
  const b = panelBrowser();
  shown = mount(App, { target: document.body });
  await settle();
  show(b, tasks, more);
  return b;
}

function show(b: PanelBrowser, tasks: TaskView[], more: Partial<Snapshot> = {}): void {
  b.say({ k: 'snapshot', snapshot: snapshot({ tasks, ...more }) });
}

function wait(ms: number): void {
  vi.advanceTimersByTime(ms);
  flushSync();
}

/** The user scrolled past the end of these calls (all when none is named). */
function scrolled(...ids: string[]): void {
  for (const w of watched) {
    const id = w.node.closest<HTMLElement>('[data-call-id]')?.dataset['callId'];
    if (w.node.isConnected && id !== undefined && (ids.length === 0 || ids.includes(id))) w.tell();
  }
}

/** Scrolled past, and the moment has passed. */
function read(...ids: string[]): void {
  scrolled(...ids);
  wait(ARM_DELAY_MS);
}

/** Holds a press-and-hold button for its whole time. */
function hold(id: string, index = 0): void {
  send(button(id, index), pointer('pointerdown'));
  wait(600);
}

const decisions = (b: PanelBrowser): Array<Extract<PanelToBg, { k: 'decision' }>> => b.sent().filter((m) => m.k === 'decision');
const locked = (id: string): boolean[] => all(id).map((e) => (e as HTMLButtonElement).disabled);
const shownCalls = (): string[] => all('approval-call').map((e) => e.dataset['callId'] ?? '');
const answer = (calls: CallPreview[], allow: boolean, remember: 'once' | 'task' = 'once', task = 't1'): PanelToBg => ({
  k: 'decision',
  task,
  calls: calls.map((c) => ({ call_id: c.call_id, preview: c.preview })),
  allow,
  remember,
});
const request = (calls: CallPreview[]): TaskView => waiting(calls);

/** An untrusted press: what a script makes, sent to a button whether or not it is locked. */
function scripted(id: string, index = 0): void {
  send(button(id, index), new MouseEvent('click', { bubbles: true, cancelable: true }));
}

describe('a request that has just appeared', () => {
  const two = [call('a'), call('b')];

  it('cannot be answered until the end of each change was on screen and a moment passed', async () => {
    const b = await panel([request(two)]);
    expect(locked('allow-call')).toEqual([true, true]);
    expect(locked('deny-call')).toEqual([true, true]);
    expect(locked('allow-all')).toEqual([true]);
    expect(locked('deny-all')).toEqual([true]);
    expect(words('locked-hint')).toBe('Read what will change first.');
    wait(60_000);
    for (const id of ['allow-call', 'deny-call', 'allow-all', 'deny-all']) click(id);
    scrolled();
    wait(ARM_DELAY_MS - 1);
    click('allow-call');
    click('allow-all');
    expect(decisions(b)).toEqual([]);
    wait(1);
    expect(locked('allow-call')).toEqual([false, false]);
    expect(locked('allow-all')).toEqual([false]);
    expect(one('locked-hint')).toBeNull();
  });

  it('unlocks only what was read; the buttons for all wait for every change', async () => {
    const b = await panel([request(two)]);
    read('a');
    expect(locked('allow-call')).toEqual([false, true]);
    expect(locked('allow-all')).toEqual([true]);
    expect(words('locked-hint-all')).toBe('Scroll through every change to unlock these buttons.');
    click('allow-call', 1);
    click('allow-all');
    click('allow-call', 0);
    expect(decisions(b)).toEqual([answer([call('a')], true)]);
  });

  it('that takes the place of the one just answered is locked, whatever the pointer does', async () => {
    const b = await panel([request([call('a')])]);
    read();
    click('allow-call');
    show(b, [request([call('n')])]);
    click('allow-call');
    expect(decisions(b)).toEqual([answer([call('a')], true)]);
    expect(locked('allow-call')).toEqual([true]);
  });

  it('sent again with other changes for the same call is locked, and the old preview is never sent', async () => {
    const before = call('a');
    const after = call('a', { preview: 'n'.repeat(43), effects: [{ op: 'write', path: '/home/u/other.txt' }] });
    const b = await panel([request([before])]);
    read();
    show(b, [request([after])]);
    expect(locked('allow-call')).toEqual([true]);
    expect(words('effect-path')).toBe('/home/u/other.txt');
    click('allow-call');
    expect(decisions(b)).toEqual([]);
    read();
    click('allow-call');
    expect(decisions(b)).toEqual([answer([after], true)]);
  });

  it('that grows by another part locks the buttons for all again, and says how much is shown', async () => {
    const first = waiting([call('a'), call('b')], { approval: { calls: [call('a'), call('b')], sent: {}, session: 'S', parts: { of: 2, got: [1] } } });
    const b = await panel([first]);
    expect(words('approval-parts')).toContain('1 of 2 parts');
    read();
    expect(words('allow-all')).toContain('Allow the 2 changes shown so far');
    expect(words('deny-all')).toContain('Deny the 2 shown so far');
    show(b, [request([call('a'), call('b'), call('c')])]);
    expect(one('approval-parts')).toBeNull();
    // The line about the parts is gone, so every button moved up.
    expect(locked('allow-call')).toEqual([true, true, true]);
    wait(ARM_DELAY_MS);
    expect(locked('allow-call')).toEqual([false, false, true]);
    click('allow-all');
    expect(decisions(b)).toEqual([]);
    read('c');
    click('allow-all');
    expect(decisions(b)).toEqual([answer([call('a'), call('b'), call('c')], true)]);
  });

  it('with parts still to come holds "all" to the ones shown, and says so on the button', async () => {
    const calls = [call('a'), remove('d')];
    const b = await panel([waiting(calls, { approval: { calls, sent: {}, session: 'S', parts: { of: 3, got: [1] } } })]);
    read();
    expect(words('allow-all')).toContain('Hold to allow the 2 changes shown so far');
    hold('allow-all');
    expect(decisions(b)).toEqual([answer(calls, true)]);
  });

  it('of another tab brought to the front is locked, and going back reads it again', async () => {
    const tasks = [request([call('a')]), waiting([call('b')], { task: 't2', tab: 2 })];
    const b = await panel(tasks, { tabs: [tab(), tab({ tab: 2 })] });
    read();
    await b.front(2);
    expect(shownCalls()).toEqual(['b']);
    expect(locked('allow-call')).toEqual([true]);
    click('allow-call');
    await b.front(1);
    expect(locked('allow-call')).toEqual([true]);
    expect(decisions(b)).toEqual([]);
  });

  it('keeps "Also allow for this task" unticked on another task', async () => {
    const tasks = [request([call('a')]), waiting([call('b')], { task: 't2', tab: 2 })];
    const b = await panel(tasks, { tabs: [tab(), tab({ tab: 2 })] });
    (one('remember-task') as HTMLInputElement).click();
    await b.front(2);
    expect((one('remember-task') as HTMLInputElement).checked).toBe(false);
    read();
    click('allow-call');
    expect(decisions(b)).toEqual([answer([call('b')], true, 'once', 't2')]);
  });
});

describe('a press made by a script', () => {
  it('does not start a hold on a locked button', async () => {
    const b = await panel([request([remove('d')])]);
    send(button('allow-call'), pointer('pointerdown'));
    send(button('allow-call'), key('keydown', 'Enter'));
    wait(600);
    expect(decisions(b)).toEqual([]);
  });

  it('does not answer through a locked button', async () => {
    const b = await panel([request([call('a')])]);
    scripted('allow-call');
    expect(decisions(b)).toEqual([]);
  });
});

describe('a call answered while others wait', () => {
  it('shows as sent, without buttons, and is not part of the answer for all', async () => {
    const calls = [call('a'), call('b'), call('c')];
    const b = await panel([request(calls)]);
    read();
    click('deny-call', 0);
    show(b, [waiting(calls, { approval: { calls, sent: { a: 'deny' }, session: 'S' } })]);
    expect(words('call-sent')).toBe('You denied this. Waiting for the Galamay app to confirm.');
    expect(all('allow-call')).toHaveLength(2);
    // What is below the answered call has moved: a moment passes before the rest can be answered.
    click('allow-all');
    wait(ARM_DELAY_MS);
    click('allow-all');
    expect(decisions(b)).toEqual([answer([call('a')], false), answer([call('b'), call('c')], true)]);
  });

  it('a second click does not allow the call that moved up into the answered one’s place', async () => {
    const b = await panel([request([call('a'), call('b')])]);
    read();
    click('allow-call', 0);
    show(b, [request([call('b')])]);
    click('allow-call', 0);
    click('deny-call', 0);
    expect(decisions(b)).toEqual([answer([call('a')], true)]);
    expect(one('locked-hint')).toBeNull();
    wait(ARM_DELAY_MS);
    click('allow-call', 0);
    expect(decisions(b)).toEqual([answer([call('a')], true), answer([call('b')], true)]);
  });

  it('a hold that runs while the list moves allows nothing', async () => {
    const b = await panel([request([call('a'), remove('d'), remove('e')])]);
    read();
    send(button('allow-call', 1), pointer('pointerdown'));
    show(b, [request([remove('d'), remove('e')])]);
    wait(600);
    expect(decisions(b)).toEqual([]);
  });

  it('a call that comes in below the others does not lock them', async () => {
    const b = await panel([request([call('a')])]);
    read();
    show(b, [request([call('a'), call('b')])]);
    expect(locked('allow-call')).toEqual([false, true]);
  });

  it('the changes left keep their shape, so nothing moves under the pointer', async () => {
    const folder = (id: string): CallPreview => call(id, { tool: 'fs.mkdir', effects: [{ op: 'mkdir', path: `/home/u/${id}` }] });
    const b = await panel([request([folder('a'), folder('b'), folder('c')])]);
    expect(all('approval-summary')).toHaveLength(0);
    show(b, [request([folder('b'), folder('c')])]);
    expect(all('approval-summary')).toHaveLength(0);
  });
});

describe('whatever moves the buttons locks them for a moment', () => {
  const folder = (id: string): CallPreview => call(id, { tool: 'fs.mkdir', effects: [{ op: 'mkdir', path: `/home/u/${id}` }] });
  /** Tells the panel that something on the page changed its size. */
  let resized: Array<() => void> = [];
  let stopped = 0;
  /** How far the page above the request pushes everything down. */
  let push = 0;

  beforeEach(() => {
    resized = [];
    stopped = 0;
    push = 0;
    vi.stubGlobal(
      'ResizeObserver',
      class {
        constructor(tell: () => void) {
          resized.push(tell);
        }
        observe(): void {
          return;
        }
        disconnect(): void {
          stopped++;
        }
      },
    );
    vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockImplementation(() => push);
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });
  const sizeChange = (): void => {
    for (const tell of resized) tell();
    flushSync();
  };

  it('a change that comes in and turns the others into rows', async () => {
    const b = await panel([request([folder('a'), folder('b')])]);
    read();
    expect(locked('allow-call')).toEqual([false, false]);
    show(b, [request([folder('a'), folder('b'), folder('c')])]);
    click('allow-call', 1);
    expect(locked('allow-call')).toEqual([true, true, true]);
    expect(decisions(b)).toEqual([]);
  });

  it('the line about a connection that comes back', async () => {
    const b = await panel([request([call('a')])]);
    read();
    show(b, [waiting([call('a')], { session: 'before' })]);
    wait(ARM_DELAY_MS);
    show(b, [request([call('a')])]);
    click('allow-call');
    expect(decisions(b)).toEqual([]);
    wait(ARM_DELAY_MS);
    click('allow-call');
    expect(decisions(b)).toEqual([answer([call('a')], true)]);
  });

  it('a notice above the request, whether the page has been drawn again or not', async () => {
    const b = await panel([request([call('a')])]);
    read();
    push = 60;
    click('allow-call');
    expect(decisions(b)).toEqual([]);
    expect(locked('allow-call')).toEqual([true]);
    wait(ARM_DELAY_MS);
    push = 0;
    sizeChange();
    expect(locked('allow-call')).toEqual([true]);
    wait(ARM_DELAY_MS);
    click('allow-call');
    expect(decisions(b)).toEqual([answer([call('a')], true)]);
  });

  it('but not a small button beside a text that got wider', async () => {
    const b = await panel([request([call('a')])]);
    read();
    vi.spyOn(HTMLElement.prototype, 'offsetLeft', 'get').mockImplementation(function (this: HTMLElement) {
      return this.dataset['testid']?.endsWith('-copy') === true ? 9 : 0;
    });
    expect(one('effect-path-copy')).not.toBeNull();
    sizeChange();
    expect(locked('allow-call')).toEqual([false]);
    click('allow-call');
    expect(decisions(b)).toEqual([answer([call('a')], true)]);
  });

  it('but not a shift of a hair, and not a change of size that moves none of them', async () => {
    const b = await panel([request([call('a')])]);
    read();
    push = 3;
    sizeChange();
    expect(locked('allow-call')).toEqual([false]);
    show(b, []);
    expect(stopped).toBeGreaterThan(0);
  });

  it('what comes back at once locks again, and what only comes in below does not make it longer', async () => {
    const b = await panel([request([call('a'), call('b')])]);
    read();
    show(b, [request([call('b')])]);
    wait(100);
    show(b, [request([call('a'), call('b')])]);
    expect(locked('allow-call')).toEqual([true, true]);
    wait(ARM_DELAY_MS - 100);
    show(b, [request([call('a'), call('b'), call('c')])]);
    wait(100);
    expect(locked('allow-call')).toEqual([false, false, true]);
  });
});

describe('a change that needs a hold', () => {
  const gone = [remove('d')];

  async function armed(): Promise<PanelBrowser> {
    const b = await panel([request(gone)]);
    read();
    return b;
  }

  it('is not allowed by a click, a double click, a single key press or another button of the mouse', async () => {
    const b = await armed();
    click('allow-call');
    click('allow-call');
    scripted('allow-call');
    send(button('allow-call'), new MouseEvent('dblclick', { bubbles: true }));
    send(button('allow-call'), pointer('pointerdown', 2));
    wait(600);
    send(button('allow-call'), key('keydown', 'Enter'));
    send(button('allow-call'), key('keyup', 'Enter'));
    send(button('allow-call'), key('keydown', 'a'));
    wait(600);
    expect(decisions(b)).toEqual([]);
  });

  it.each(['pointerup', 'pointerleave', 'pointercancel', 'blur'])('is not allowed when the hold ends early (%s)', async (end) => {
    const b = await armed();
    send(button('allow-call'), pointer('pointerdown'));
    wait(599);
    send(button('allow-call'), pointer(end));
    wait(600);
    expect(decisions(b)).toEqual([]);
  });

  it.each(['Enter', ' '])('is allowed once by holding "%s", however often the key repeats', async (name) => {
    const b = await armed();
    send(button('allow-call'), key('keydown', name));
    wait(300);
    send(button('allow-call'), key('keydown', name, true));
    wait(300);
    send(button('allow-call'), key('keydown', name, true));
    wait(1000);
    expect(decisions(b)).toEqual([answer(gone, true)]);
  });

  it('is allowed once by holding the button', async () => {
    const b = await armed();
    hold('allow-call');
    wait(1000);
    expect(decisions(b)).toEqual([answer(gone, true)]);
  });

  it('cannot be held before it was read', async () => {
    const b = await panel([request(gone)]);
    hold('allow-call');
    expect(decisions(b)).toEqual([]);
  });

  it('that changes while the button is held is not allowed', async () => {
    const b = await armed();
    send(button('allow-call'), pointer('pointerdown'));
    wait(300);
    show(b, [request([{ ...remove('d'), preview: 'n'.repeat(43) }])]);
    read();
    expect(decisions(b)).toEqual([]);
  });

  it('that is locked while held, by the app going away, is not allowed', async () => {
    const b = await armed();
    send(button('allow-call'), pointer('pointerdown'));
    wait(300);
    show(b, [request(gone)], { link: { kind: 'connecting' }, session: null });
    wait(600);
    expect(decisions(b)).toEqual([]);
  });

  it('of a tab left while the button is held is not allowed', async () => {
    const b = await panel([request(gone), waiting([remove('e')], { task: 't2', tab: 2 })], { tabs: [tab(), tab({ tab: 2 })] });
    read();
    send(button('allow-call'), pointer('pointerdown'));
    wait(300);
    await b.front(2);
    wait(600);
    expect(decisions(b)).toEqual([]);
  });

  it('makes the button for all a hold too, which a click does not press', async () => {
    const calls = [call('a'), remove('d')];
    const b = await panel([request(calls)]);
    read();
    expect(words('allow-all')).toContain('Hold to allow all 2 changes');
    click('allow-all');
    wait(600);
    expect(decisions(b)).toEqual([]);
    hold('allow-all');
    expect(decisions(b)).toEqual([answer(calls, true)]);
  });
});

describe('what is sent is what is shown', () => {
  const calls = [call('a'), call('b', { summary: 'Write the second file' })];

  it.each([
    ['allow-all', true],
    ['deny-all', false],
  ])('%s answers exactly the calls on screen, each with its preview, once', async (id, allow) => {
    const b = await panel([request(calls)]);
    read();
    expect(shownCalls()).toEqual(['a', 'b']);
    click(id);
    expect(decisions(b)).toEqual([answer(calls, allow)]);
  });

  it('Deny answers one call and never remembers it for the task', async () => {
    const b = await panel([request(calls)]);
    read();
    (one('remember-task') as HTMLInputElement).click();
    click('deny-call', 1);
    click('allow-call', 0);
    expect(decisions(b)).toEqual([answer([call('b')], false), answer([call('a')], true, 'task')]);
  });

  it('remembering is not offered, and not sent, once a delete is among the changes', async () => {
    const b = await panel([request([call('a')])]);
    (one('remember-task') as HTMLInputElement).click();
    show(b, [request([call('a'), remove('d')])]);
    read();
    expect(one('remember-task')).toBeNull();
    click('allow-call', 0);
    expect(decisions(b)).toEqual([answer([call('a')], true, 'once')]);
  });

  it('the screen, the clipboard: only Deny, and no button for all that allows', async () => {
    const own = call('s', { tool: 'screen.capture', risk: 'external', effects: [], external: { server: 'Galamay', tool: 'screen.capture', arguments: '{}', complete: true, read_only: true, destructive: false } });
    const b = await panel([request([call('a'), own])]);
    read();
    expect(all('allow-call')).toHaveLength(1);
    expect(words('app-only-note')).toBe(APP_ONLY_WORDS);
    expect(words('app-only-batch')).toBe(APP_ONLY_WORDS);
    expect(one('allow-all')).toBeNull();
    click('deny-all');
    expect(decisions(b)).toEqual([answer([call('a'), own], false)]);
  });

  it("a script in a server tool's call is shown as its own lines, with their spaces", async () => {
    const code = 'if ready:\n    remove("old")\n\n\nbuild()';
    await panel([request([call('s', { tool: 'mcp.studio.run', risk: 'external', effects: [], external: { server: 'studio', tool: 'run', arguments: JSON.stringify({ code, wait: true }, null, 2), complete: true, read_only: false, destructive: true } })])]);
    expect(all('argument').map((e) => [...e.children].map((x) => x.textContent))).toEqual([
      ['code', code],
      ['wait', 'true'],
    ]);
  });

  it('Galamay’s own tools are not called another program’s', async () => {
    const own = call('s', { tool: 'clipboard.write', risk: 'external', effects: [], external: { server: 'Galamay', tool: 'clipboard.write', arguments: '{"text":"x"}', complete: true, read_only: false, destructive: true } });
    await panel([request([own])]);
    expect(page()).not.toContain('a program Galamay does not control');
    expect(page()).not.toContain("The server's words");
    expect(words('external-warning')).toBe('The AI asks to put text on your clipboard.');
    expect(words('external-arguments')).toBe('{"text":"x"}');
    expect(one('external-incomplete')).toBeNull();
  });

  it('says so when the text for the clipboard is longer than what is shown', async () => {
    const own = call('s', { tool: 'clipboard.write', risk: 'external', effects: [], external: { server: 'Galamay', tool: 'clipboard.write', arguments: '{"text":"x', complete: false, read_only: false, destructive: true } });
    await panel([request([own])]);
    expect(words('external-incomplete')).toBe('Not all of it is shown.');
  });

  it('a request from before a reconnect cannot be answered until the app sends it again', async () => {
    const old = waiting([call('a')], { session: 'before' });
    const b = await panel([old]);
    read();
    expect(one('approval-checking')).not.toBeNull();
    expect(locked('allow-call')).toEqual([true]);
    click('allow-call');
    expect(decisions(b)).toEqual([]);
    show(b, [request([call('a')])]);
    wait(ARM_DELAY_MS);
    click('allow-call');
    expect(decisions(b)).toEqual([answer([call('a')], true)]);
  });

  it('nothing can be answered while the app is away', async () => {
    const b = await panel([request([call('a')])], { link: { kind: 'disconnected', retryInMs: 1000, found: 'nothing' }, session: null });
    read();
    expect(one('approval-offline')).not.toBeNull();
    click('allow-call');
    click('deny-call');
    expect(decisions(b)).toEqual([]);
  });

  it('a second press before the background answered repeats the same answer, never another one', async () => {
    const b = await panel([request(calls)]);
    read();
    click('allow-call', 0);
    click('allow-call', 0);
    expect(decisions(b)).toEqual([answer([call('a')], true), answer([call('a')], true)]);
  });
});

/** Characters that are invisible or turn text around. None may reach the screen as itself. */
const UNSEEN = /[^\P{Cc}\n\t]|[\p{Cf}\p{Zl}\p{Zp}]/u;
const TRICKS = '\u{202E}\u{200B}\u{200F}\u{2066}\u{FEFF}\u{0007}';
const ESCAPED = ['\\u{202E}', '\\u{200B}', '\\u{200F}', '\\u{2066}', '\\u{FEFF}', '\\u{7}'];

/** Everything a user can read or be read to: the text and the labels. */
function readable(): string {
  const labels = [...document.querySelectorAll('*')].flatMap((e) => ['title', 'aria-label', 'alt'].map((a) => e.getAttribute(a) ?? ''));
  return [document.body.textContent, ...labels].join('\n');
}

describe('nothing in a request hides or reorders what is read', () => {
  const evil = (name: string): string => `${name}${TRICKS}end`;

  const kinds: Array<[string, CallPreview]> = [
    ['paths, the summary and the reason', call('a', { summary: evil('Write '), reason: evil('because '), effects: [{ op: 'move', from: evil('/home/u/from'), to: evil('/home/u/to') }] })],
    [
      'the lines a file gets',
      call('a', { content: { kind: 'new', added: 1, removed: 0, complete: true, lines: [{ op: 'add', new: 1, text: evil('echo ') }] } }),
    ],
    [
      'a command',
      call('a', { tool: 'cmd.run', risk: 'run', effects: [{ op: 'run', path: evil('/home/u/') }], command: { line: evil('tool '), program: evil('tool'), args: [evil('--x=')], background: false, wait_secs: 5, at_limit: 'stop' } }),
    ],
    ['a tool of a server', call('a', { tool: 'mcp.x.y', risk: 'external', effects: [], external: { server: evil('srv'), tool: evil('do'), arguments: evil('{"a":"'), complete: true, read_only: false, destructive: false } })],
    ['the text for another chat', call('a', { tool: 'chat.ask', risk: 'external', effects: [], external: { server: 'Galamay', tool: 'chat.ask', arguments: evil('please '), complete: true, read_only: false, destructive: false } })],
    ['the name of a tool nobody knows', call('a', { tool: evil('fs.read'), effects: [] })],
    ['what a folder holds', call('a', { tool: 'fs.delete', risk: 'delete', effects: [{ op: 'delete', path: '/home/u/d' }], contents: { files: 1, folders: 0, bytes: 5, sample: [evil('inside')], more: 0, complete: true } })],
  ];

  it.each(kinds)('%s', async (_what, c) => {
    await panel([request([c])]);
    const seenText = readable();
    expect(UNSEEN.exec(seenText)?.[0].codePointAt(0)).toBeUndefined();
    for (const escape of ESCAPED) expect(seenText).toContain(escape);
  });

  it('a very long command of many lines is there to the last argument', async () => {
    const line = Array.from({ length: 400 }, (_, i) => `echo step ${String(i)}`).join('\n');
    const args = ['-c', line];
    await panel([request([call('a', { tool: 'cmd.run', risk: 'run', effects: [], command: { line, program: 'sh', args, background: true, wait_secs: 5, at_limit: 'stop' } })])]);
    expect(words('command-line')).toContain('echo step 0 echo step 1');
    expect(one('command-line')?.textContent).toBe(line);
    expect(all('command-arg').map((a) => a.textContent)).toEqual(args);
  });

  it('a very long path keeps its whole text, is cut where it says so and opens', async () => {
    const path = `/home/u/${'deep/'.repeat(200)}the-real-name.sh`;
    await panel([request([call('a', { effects: [{ op: 'write', path }] })])]);
    expect(one('effect-path')?.textContent).toBe(path);
    expect(one('effect-path')?.dataset['cut']).toBe('true');
    const open = [...document.querySelectorAll('button')].find((b) => b.textContent.trim().startsWith('Show all'));
    expect(open?.textContent.trim()).toBe(`Show all ${path.length.toLocaleString('en')} characters`);
    open?.click();
    flushSync();
    expect(one('effect-path')?.dataset['cut']).toBeUndefined();
  });

  it('a very long summary keeps its whole text behind "Show all"', async () => {
    const summary = `Write ${'x'.repeat(900)} and then the rest`;
    await panel([request([call('a', { summary })])]);
    expect(one('approval-summary')?.textContent).toBe(summary);
    expect(page()).toContain(`Show all ${summary.length.toLocaleString('en')} characters`);
  });
});
