// What an approval must not do and what it must still say: presses that land
// before the screen caught up, answers the app refuses, requests the engine
// could not describe fully, and the choice of a window or of a whole batch.
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import HoldButton from '../../src/lib/components/HoldButton.svelte';
import ExtraCallView from '../../src/lib/components/ExtraCallView.svelte';
import { ARM_DELAY_MS } from '../../src/lib/approval.ts';
import { language, setLanguage } from '../../src/generated/i18n/tr.ts';
import { AppFailure } from '../../src/lib/backend.ts';
import type { AppState } from '../../src/lib/state.svelte.ts';
import type { CallPreview, CommandPreview, ExtraPreview, PendingApproval, WebSettings } from '../../src/lib/types.ts';
import { observed, showAll } from './setup.ts';
import {
  allByTestId,
  approval,
  buttonByText,
  byTestId,
  chatLabel,
  click,
  preview,
  render,
  row,
  settle,
  snapshot,
  started,
  type FakeBackend,
} from './helpers.ts';

const T = 't00000000000000a1';

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

function readAndWait(): void {
  showAll();
  flushSync();
  vi.advanceTimersByTime(ARM_DELAY_MS + 10);
  flushSync();
}

/** A press with no redraw after it, as a second press can land before the screen is drawn again. */
function press(el: Element): void {
  (el as HTMLElement).click();
}

const button = (root: ParentNode, id: string): HTMLButtonElement => byTestId<HTMLButtonElement>(root, id);
const absent = (root: ParentNode, id: string): boolean => root.querySelector(`[data-testid="${id}"]`) === null;

interface Setup {
  app: AppState;
  backend: FakeBackend;
  target: HTMLElement;
}

async function setup(list: PendingApproval[], prepare: (b: FakeBackend) => void = () => undefined): Promise<Setup> {
  const { app, backend } = await started(
    snapshot({ approvals: list, history: list.map((p) => row({ task: p.task, live: true, state: 'running' })) }),
  );
  prepare(backend);
  app.screen = 'approvals';
  await settle();
  const { target } = render(ApprovalsScreen, { app });
  return { app, backend, target };
}

async function arrive(app: AppState, backend: FakeBackend, list: PendingApproval[]): Promise<void> {
  backend.approvals.mockResolvedValue(list);
  app.invalidate('approvals');
  await app.flush();
  flushSync();
}

const command = (over: Partial<CommandPreview> = {}): CommandPreview => ({
  program: 'C:/Windows/System32/hostname.exe',
  args: [],
  line: 'hostname.exe',
  cwd: 'C:/Users/me/Projects',
  shell: false,
  background: false,
  ...over,
} as CommandPreview);

const commandCall = (over: Partial<CallPreview> = {}): CallPreview =>
  preview({
    call_id: 'r1',
    tool: 'run.command',
    summary: 'Run hostname.exe',
    risk: 'run',
    reversible: false,
    effects: [{ op: 'run', path: 'C:/Users/me/Projects' }],
    command: command(),
    ...over,
  });

const offered = (call: CallPreview): PendingApproval => ({ ...approval(T, [call]), offers: [{ exact: true, any: true }] });

const webCall = (): CallPreview =>
  preview({
    call_id: 'w1',
    tool: 'web.fetch',
    summary: 'Fetch a page from example.com',
    risk: 'external',
    reversible: false,
    effects: [],
    external: {
      server: 'galamay.web',
      tool: 'web.fetch',
      arguments: '{"url":"https://example.com/a"}',
      complete: true,
      read_only: true,
      destructive: false,
    },
  });

const listable: WebSettings = { enabled: true, allow_local: false, read_hosts: [], write_hosts: [], search_source: 'duckduckgo', searxng_url: '' };

describe('A press that lands before the screen locked', () => {
  it('decides nothing: the first answer is the only one', async () => {
    const p = preview();
    const { backend, target } = await setup([approval(T, [p])]);
    readAndWait();
    const allow = button(target, 'allow');
    const deny = button(target, 'deny');
    press(deny);
    press(allow);
    await settle();
    expect(backend.decide).toHaveBeenCalledTimes(1);
    expect(backend.decide).toHaveBeenCalledWith({ task: T, calls: [p], allow: false, remember: 'once' });
  });

  it('makes no rule for a command that was just denied', async () => {
    const { backend, target } = await setup([offered(commandCall())]);
    readAndWait();
    const always = button(target, 'always-exact');
    press(button(target, 'deny'));
    press(always);
    await settle();
    expect(backend.allowCommandAlways).not.toHaveBeenCalled();
    expect(backend.decide).toHaveBeenCalledTimes(1);
    expect(backend.decide.mock.calls[0]?.[0].allow).toBe(false);
  });

  it('lists no host for a request that was just denied', async () => {
    const { backend, target } = await setup([approval(T, [webCall()])], (b) => b.webSettings.mockResolvedValue(listable));
    readAndWait();
    const host = button(target, 'allow-host');
    press(button(target, 'deny'));
    press(host);
    await settle();
    expect(backend.setWebSettings).not.toHaveBeenCalled();
    expect(backend.decide).toHaveBeenCalledTimes(1);
    expect(backend.decide.mock.calls[0]?.[0].allow).toBe(false);
  });

  it('makes one rule and allows once when "always allow" is pressed twice', async () => {
    const call = commandCall();
    const { backend, target } = await setup([offered(call)]);
    readAndWait();
    const always = button(target, 'always-exact');
    press(always);
    press(always);
    await settle();
    expect(backend.allowCommandAlways).toHaveBeenCalledTimes(1);
    expect(backend.decide).toHaveBeenCalledTimes(1);
    expect(backend.decide).toHaveBeenCalledWith({ task: T, calls: [call], allow: true, remember: 'once' });
    expect(absent(target, 'approval-error')).toBe(true);
  });
});

describe('A list that moves while "always allow" is being saved', () => {
  const T0 = 't00000000000000a0';

  it('the command it was pressed for is still allowed', async () => {
    const call = commandCall();
    const { app, backend, target } = await setup([offered(call)]);
    readAndWait();
    let saved: () => void = () => undefined;
    const rule = await backend.allowCommandAlways(T, 'r1', call.preview, false);
    backend.allowCommandAlways.mockClear();
    backend.allowCommandAlways.mockImplementationOnce(() => new Promise((r) => (saved = () => r(rule))));
    press(button(target, 'always-exact'));
    await arrive(app, backend, [approval(T0, [preview({ call_id: 'n1' })]), offered(call)]);
    saved();
    await settle();
    expect(backend.decide.mock.calls.map(([d]) => [d.task, d.allow])).toEqual([[T, true]]);
  });

  it('the page it was pressed for is still allowed', async () => {
    const call = webCall();
    const { app, backend, target } = await setup([approval(T, [call])], (b) => b.webSettings.mockResolvedValue(listable));
    readAndWait();
    let saved: () => void = () => undefined;
    backend.setWebSettings.mockImplementationOnce((s) => new Promise((r) => (saved = () => r(s))));
    press(button(target, 'allow-host'));
    await arrive(app, backend, [approval(T0, [preview({ call_id: 'n1' })]), approval(T, [call])]);
    saved();
    await settle();
    expect(backend.decide.mock.calls.map(([d]) => [d.task, d.allow])).toEqual([[T, true]]);
  });
});

describe('An answer the app refuses', () => {
  it('is said on the card, which can be closed and answered again', async () => {
    const p = preview();
    const { backend, target } = await setup([approval(T, [p])]);
    readAndWait();
    backend.decide.mockRejectedValueOnce({ code: 'refused', message: 'That task has ended.' });
    click(button(target, 'allow'));
    await settle();
    const error = byTestId(target, 'approval-error');
    expect(error.textContent).toContain('That task has ended.');
    expect(target.textContent).not.toContain('Answer sent.');
    expect(button(target, 'allow').disabled).toBe(false);

    click(buttonByText(error, 'Dismiss'));
    expect(absent(target, 'approval-error')).toBe(true);
    click(button(target, 'allow'));
    await settle();
    expect(backend.decide).toHaveBeenCalledTimes(2);
    expect(target.textContent).toContain('Answer sent.');
  });

  it('is said on the row of a simple change, and Deny on a row sends a no', async () => {
    const calls = [0, 1, 2].map((i) =>
      preview({
        call_id: `m${String(i)}`,
        summary: `Make folder ${String(i)}`,
        effects: [{ op: 'mkdir', path: `C:/Users/me/new-${String(i)}` }],
      }),
    );
    const { backend, target } = await setup([approval(T, calls)]);
    readAndWait();
    const cards = allByTestId(target, 'approval-call');
    const first = cards[0] as HTMLElement;
    expect(first.hasAttribute('data-row')).toBe(true);
    backend.decide.mockRejectedValueOnce({ code: 'refused', message: 'That task has ended.' });
    click(button(first, 'deny'));
    await settle();
    expect(backend.decide).toHaveBeenCalledWith({ task: T, calls: [calls[0]], allow: false, remember: 'once' });
    expect(byTestId(first, 'approval-error').textContent).toContain('That task has ended.');
    expect(absent(cards[1] as HTMLElement, 'approval-error')).toBe(true);
    click(buttonByText(byTestId(first, 'approval-error'), 'Dismiss'));
    expect(absent(first, 'approval-error')).toBe(true);
  });
});

describe('The "this request changed" note', () => {
  const changedTo = async (calls: CallPreview[], next: CallPreview[]): Promise<Setup> => {
    const s = await setup([approval(T, calls)]);
    readAndWait();
    s.backend.decide.mockRejectedValueOnce({ code: 'changed', message: 'This request changed; nothing was decided.' });
    s.backend.approvals.mockResolvedValue([approval(T, next)]);
    click(allByTestId(s.target, 'allow')[0] as Element);
    await settle();
    return s;
  };
  const move = (to: string, id = 'c1'): CallPreview =>
    preview({ call_id: id, effects: [{ op: 'move', from: 'C:/Users/me/a.txt', to }] });

  it('can be closed on a card', async () => {
    const { target } = await changedTo([move('C:/Users/me/b.txt')], [move('C:/Users/me/c.txt')]);
    const note = byTestId(target, 'request-changed');
    click(buttonByText(note, 'Dismiss'));
    expect(absent(target, 'request-changed')).toBe(true);
    expect(byTestId(target, 'effects').textContent).toContain('C:/Users/me/c.txt');
  });

  it('is shown on a row of simple changes, and can be closed there', async () => {
    const others = [move('C:/Users/me/x.txt', 'c2'), move('C:/Users/me/y.txt', 'c3')];
    const { target } = await changedTo([move('C:/Users/me/b.txt'), ...others], [move('C:/Users/me/c.txt'), ...others]);
    const first = allByTestId(target, 'approval-call')[0] as HTMLElement;
    expect(first.hasAttribute('data-row')).toBe(true);
    expect(byTestId(first, 'request-changed').textContent).toContain('This request changed; nothing was decided.');
    expect(button(first, 'allow').disabled).toBe(true);
    click(buttonByText(byTestId(first, 'request-changed'), 'Dismiss'));
    expect(absent(target, 'request-changed')).toBe(true);
  });

  it('can be closed above the list too', async () => {
    const { app, backend, target } = await setup([approval(T, [preview()])]);
    readAndWait();
    await arrive(app, backend, []);
    click(buttonByText(byTestId(target, 'withdrawn'), 'Dismiss'));
    expect(absent(target, 'withdrawn')).toBe(true);
    expect(app.withdrawn).toBeNull();
  });
});

describe('A request the engine could describe only in part', () => {
  it('says that no paths were listed', async () => {
    const { target } = await setup([approval(T, [preview({ effects: [] })])]);
    expect(byTestId(target, 'effects').textContent).toContain('The engine did not list the paths for this request.');
  });

  it('never writes "undefined" for a path that is missing', async () => {
    const { target } = await setup([approval(T, [preview({ effects: [{ op: 'move' }, { op: 'delete' }] })])]);
    const text = byTestId(target, 'effects').textContent;
    expect(target.querySelectorAll('.effect')).toHaveLength(2);
    expect(text).not.toContain('undefined');
  });

  it('shows a command whose folder was not listed without making one up', async () => {
    const { target } = await setup([approval(T, [commandCall({ effects: [] })])]);
    const view = byTestId(target, 'command-call');
    expect(view.textContent).toContain('hostname.exe');
    expect(view.textContent).not.toContain('undefined');
    expect(view.textContent).not.toContain('null');
  });

  it('gives the counts of a folder with no sample, and no empty list', async () => {
    const call = preview({
      risk: 'delete',
      effects: [{ op: 'delete', path: 'C:/Users/me/Old' }],
      contents: { files: 3, folders: 0, bytes: 30, sample: [], more: 0, complete: true },
    });
    const { target } = await setup([approval(T, [call])]);
    expect(byTestId(target, 'contents-counts').textContent).toContain('3 files');
    expect(absent(target, 'contents-sample')).toBe(true);
  });

  it('keeps a delete locked until a long sample of the folder was scrolled to its end', async () => {
    const call = preview({
      risk: 'delete',
      effects: [{ op: 'delete', path: 'C:/Users/me/Old' }],
      contents: { files: 10, folders: 0, bytes: 100, sample: Array.from({ length: 10 }, (_, i) => `f${String(i)}.txt`), more: 0, complete: true },
    });
    const { target } = await setup([approval(T, [call])]);
    const sample = byTestId(target, 'contents-sample');
    // Everything but the end of the sample's box has been on screen.
    for (const e of observed) {
      if (!e.disconnected && !sample.contains(e.node)) e.cb([{ isIntersecting: true, target: e.node }]);
    }
    vi.advanceTimersByTime(ARM_DELAY_MS * 3);
    flushSync();
    expect(button(target, 'allow').disabled).toBe(true);
    readAndWait();
    expect(button(target, 'allow').disabled).toBe(false);
  });

  it("repeats only what a tool server says of its tool, and that it can be wrong", async () => {
    const tool = (call_id: string, read_only: boolean, destructive: boolean): CallPreview =>
      preview({
        call_id,
        tool: 'mcp.notes.wipe',
        risk: 'external',
        reversible: false,
        effects: [],
        external: { server: 'notes', tool: 'wipe', arguments: '{}', complete: true, read_only, destructive },
      });
    const { target } = await setup([approval(T, [tool('a', false, true)]), approval('t2', [tool('b', true, false)])]);
    const [destroys, reads] = allByTestId(target, 'external-call');
    expect(destroys?.textContent).toContain('may destroy something');
    expect(destroys?.textContent).not.toContain('only reads');
    expect(destroys?.textContent).toContain('A server can be wrong about this.');
    expect(reads?.textContent).toContain('only reads');
    expect(reads?.textContent).not.toContain('destroy something');
  });
});

describe('A hold that confirms a delete', () => {
  const del = (): CallPreview =>
    preview({ tool: 'fs.delete', risk: 'delete', effects: [{ op: 'delete', path: 'C:/Users/me/a.txt' }] });
  const pointer = (el: Element, type: string, mouse = 0): void => {
    el.dispatchEvent(new MouseEvent(type, { bubbles: true, button: mouse }));
    flushSync();
  };
  const HOLD = 600;

  it('sends the answer when held to the end', async () => {
    const p = del();
    const { backend, target } = await setup([approval(T, [p])]);
    readAndWait();
    pointer(button(target, 'allow'), 'pointerdown');
    vi.advanceTimersByTime(HOLD - 10);
    expect(backend.decide).not.toHaveBeenCalled();
    vi.advanceTimersByTime(20);
    await settle();
    expect(backend.decide).toHaveBeenCalledWith({ task: T, calls: [p], allow: true, remember: 'once' });
  });

  it('confirms nothing when the request was answered another way while it was held', async () => {
    const { app, backend, target } = await setup([approval(T, [del()])]);
    readAndWait();
    pointer(button(target, 'allow'), 'pointerdown');
    // The lock arrives before the screen is drawn again.
    app.busy.add(`decide:${T}`);
    vi.advanceTimersByTime(HOLD * 2);
    await settle();
    expect(backend.decide).not.toHaveBeenCalled();
  });

  it('is not started by the right mouse button, and Tab passes through it', () => {
    const onconfirm = vi.fn();
    const { target } = render(HoldButton, { label: 'Delete', onconfirm, testid: 'hold' });
    const hold = button(target, 'hold');
    pointer(hold, 'pointerdown', 2);
    vi.advanceTimersByTime(HOLD * 2);
    for (const type of ['keydown', 'keyup']) {
      const tab = new KeyboardEvent(type, { key: 'Tab', bubbles: true, cancelable: true });
      hold.dispatchEvent(tab);
      // Not taken from the keyboard user: the focus still moves on.
      expect(tab.defaultPrevented).toBe(false);
    }
    vi.advanceTimersByTime(HOLD * 2);
    expect(onconfirm).not.toHaveBeenCalled();
  });
});

describe('Answering a whole request at once', () => {
  const write = (id: string, name: string): CallPreview =>
    preview({ call_id: id, tool: 'fs.write', summary: `Write ${name}`, effects: [{ op: 'write', path: `C:/Users/me/${name}` }] });
  const two = (): CallPreview[] => [write('c1', 'a.txt'), write('c2', 'b.txt')];

  it('remembers for the task only when the box is ticked, and never with a no', async () => {
    const calls = two();
    for (const [ticked, answer, remember] of [
      [false, 'allow-all', 'once'],
      [true, 'allow-all', 'task'],
      [true, 'deny-all', 'once'],
    ] as const) {
      const { backend, target } = await setup([approval(T, calls)]);
      const batch = byTestId(target, 'batch');
      const box = batch.querySelector('input') as HTMLInputElement;
      expect(box.disabled).toBe(true);
      readAndWait();
      if (ticked) click(box);
      expect(box.checked).toBe(ticked);
      click(button(batch, answer));
      await settle();
      expect(backend.decide).toHaveBeenCalledWith({ task: T, calls, allow: answer === 'allow-all', remember });
      document.body.replaceChildren();
    }
  });

  it('sends nothing when a newer request came in at that moment', async () => {
    const { app, backend, target } = await setup([approval(T, two())]);
    readAndWait();
    const all = button(target, 'allow-all');
    // The new request is in, the screen is not drawn again yet.
    const newer = [approval(T, [write('c1', 'a.txt'), write('c2', 'other.txt')])];
    backend.approvals.mockResolvedValue(newer);
    app.approvals = newer;
    press(all);
    await settle();
    expect(backend.decide).not.toHaveBeenCalled();
    expect(button(target, 'allow-all').disabled).toBe(true);
  });

  it('does not take the second press of a double click for the request that moved up into its place', async () => {
    const T2 = 't00000000000000b2';
    const later = approval(T2, [write('d1', 'later.txt')]);
    const { app, backend, target } = await setup([approval(T, two()), later]);
    readAndWait();
    const first = (id: string): HTMLButtonElement => button(target, id);
    click(first('allow'));
    await arrive(app, backend, [approval(T, [write('c2', 'b.txt')]), later]);
    for (const id of ['allow', 'deny']) {
      expect(allByTestId<HTMLButtonElement>(target, id).map((b) => b.disabled)).toEqual([true, true]);
      press(first(id));
    }
    vi.advanceTimersByTime(ARM_DELAY_MS - 1);
    // Another one goes before the list held still: the wait starts again.
    await arrive(app, backend, [later]);
    vi.advanceTimersByTime(ARM_DELAY_MS - 1);
    flushSync();
    press(first('allow'));
    expect(backend.decide).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(1);
    flushSync();
    click(first('allow'));
    await settle();
    expect(backend.decide.mock.calls.map(([d]) => d.calls.map((c) => c.call_id))).toEqual([['c1'], ['d1']]);
  });

  it('locks when something above the requests comes or goes, or only pushes them', async () => {
    const { app, backend, target } = await setup([approval(T, two())]);
    readAndWait();
    const states = (): boolean[] => ['allow', 'deny', 'allow-all', 'deny-all'].map((id) => button(target, id).disabled);
    expect(states()).not.toContain(true);
    for (const text of ['A request is gone.', null]) {
      app.withdrawn = text;
      press(button(target, 'allow'));
      flushSync();
      expect(states()).not.toContain(false);
      vi.advanceTimersByTime(ARM_DELAY_MS);
      flushSync();
      expect(states()).not.toContain(true);
    }
    // Something the list does not know of, such as a note that was closed.
    const top = vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockReturnValue(60);
    try {
      press(button(target, 'deny-all'));
      flushSync();
      expect(states()).not.toContain(false);
      await settle();
      expect(backend.decide).not.toHaveBeenCalled();
    } finally {
      top.mockRestore();
    }
  });

  it('keeps the buttons unlocked when a request only comes in below', async () => {
    const { app, backend, target } = await setup([approval(T, two())]);
    readAndWait();
    await arrive(app, backend, [approval(T, two()), approval('t00000000000000b2', [write('d1', 'later.txt')])]);
    expect(allByTestId<HTMLButtonElement>(target, 'allow').map((b) => b.disabled)).toEqual([false, false, true]);
    expect(button(target, 'allow-all').disabled).toBe(false);
  });

  it('says why the app refused it, until that is closed', async () => {
    const { backend, target } = await setup([approval(T, two())]);
    readAndWait();
    backend.decide.mockRejectedValueOnce({ code: 'refused', message: 'That task has ended.' });
    click(button(target, 'deny-all'));
    await settle();
    const batch = byTestId(target, 'batch');
    expect(batch.textContent).toContain('That task has ended.');
    click(buttonByText(batch, 'Dismiss'));
    expect(batch.textContent).not.toContain('That task has ended.');
  });

  it('needs a hold when one of them deletes, and then sends them all', async () => {
    const calls = [write('c1', 'a.txt'), preview({ call_id: 'c2', tool: 'fs.delete', risk: 'delete', effects: [{ op: 'delete', path: 'C:/Users/me/b.txt' }] })];
    const { backend, target } = await setup([approval(T, calls)]);
    readAndWait();
    const all = button(byTestId(target, 'batch'), 'allow-all');
    click(all);
    await settle();
    expect(backend.decide).not.toHaveBeenCalled();
    all.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    flushSync();
    vi.advanceTimersByTime(700);
    await settle();
    expect(backend.decide).toHaveBeenCalledWith({ task: T, calls, allow: true, remember: 'once' });
  });
});

describe('What heads a request', () => {
  it('names a connected program and the access it has', async () => {
    const waiting: PendingApproval = { ...approval(T, [preview()], chatLabel({ site: 'program', site_name: 'Editor' })), access: 'read_only' };
    const { target } = await setup([waiting]);
    expect(byTestId(target, 'approval-from-program').textContent).toContain('another program on this computer');
    expect(byTestId(target, 'approval-chat').textContent).not.toContain('From the chat');
    const access = byTestId(target, 'approval-access').textContent.replace(/\s+/g, ' ');
    expect(access).toContain('Access of this program');
    expect(access).toContain('Read only');
  });

  it('says which of the changes the note about rows is about, when not all are rows', async () => {
    const made = [0, 1, 2].map((i) =>
      preview({ call_id: `m${String(i)}`, reason: '', effects: [{ op: 'mkdir', path: `C:/Users/me/n${String(i)}` }] }),
    );
    const del = preview({ call_id: 'd', tool: 'fs.delete', risk: 'delete', reason: 'Deleting loses files.', effects: [{ op: 'delete', path: 'C:/Users/me/a' }] });
    const { target } = await setup([approval(T, [...made, del])]);
    const note = byTestId(target, 'rows-note');
    expect(note.textContent).toContain('Each change shown in one row');
    // No shared reason was given, so no empty line is drawn for one.
    expect(note.querySelectorAll('p')).toHaveLength(1);
  });

  it('keeps what was read when more changes join a request and its cards become rows', async () => {
    const made = (i: number): CallPreview =>
      preview({ call_id: `m${String(i)}`, effects: [{ op: 'mkdir', path: `C:/Users/me/n${String(i)}` }] });
    const { app, backend, target } = await setup([approval(T, [made(0), made(1)])]);
    readAndWait();
    await arrive(app, backend, [approval(T, [made(0), made(1), made(2)])]);
    const cards = allByTestId(target, 'approval-call');
    expect(cards.every((c) => c.hasAttribute('data-row'))).toBe(true);
    // The end of the two read rows comes on screen again; the new one does not.
    const third = cards[2] as HTMLElement;
    for (const e of observed) {
      if (!e.disconnected && !third.contains(e.node)) e.cb([{ isIntersecting: true, target: e.node }]);
    }
    vi.advanceTimersByTime(ARM_DELAY_MS * 2);
    flushSync();
    expect(cards.map((c) => button(c, 'allow').disabled)).toEqual([false, false, true]);
    click(button(cards[1] as HTMLElement, 'allow'));
    await settle();
    expect(backend.decide).toHaveBeenCalledWith({ task: T, calls: [made(1)], allow: true, remember: 'once' });
  });
});

describe('A clipboard or screen call', () => {
  const extraCall = (extra: ExtraPreview, over: Partial<CallPreview> = {}): CallPreview =>
    preview({ call_id: 'x1', tool: 'screen.capture', risk: 'external', reversible: false, effects: [], extra, ...over });
  const pick: ExtraPreview = { kind: 'screen', text_complete: true, choose_window: true };

  async function loadWindows(target: HTMLElement): Promise<void> {
    click(button(target, 'windows-load'));
    await settle();
  }

  it('says so when there is no window to choose, and stays locked', async () => {
    const { target } = await setup([approval(T, [extraCall(pick)])]);
    readAndWait();
    await loadWindows(target);
    expect(absent(target, 'windows-none')).toBe(false);
    expect(absent(target, 'windows')).toBe(true);
    expect(button(target, 'allow').disabled).toBe(true);
  });

  it('says why the windows could not be listed, and lets the user try again', async () => {
    const { backend, target } = await setup([approval(T, [extraCall(pick)])]);
    backend.captureWindows.mockRejectedValueOnce(new AppFailure('failed', 'Screen capture is not allowed.'));
    await loadWindows(target);
    expect(byTestId(target, 'extra-error').textContent).toContain('Screen capture is not allowed.');
    click(buttonByText(byTestId(target, 'extra-error'), 'Dismiss'));
    expect(absent(target, 'extra-error')).toBe(true);
    // What is not an error message is not shown as one.
    backend.captureWindows.mockRejectedValueOnce({ odd: true });
    await loadWindows(target);
    expect(byTestId(target, 'extra-error').textContent).toContain('The windows could not be listed.');
    backend.captureWindows.mockResolvedValue([{ id: 3, title: 'Notes', app: 'editor' }]);
    await loadWindows(target);
    expect(absent(target, 'extra-error')).toBe(true);
    expect(allByTestId(target, 'window-option')).toHaveLength(1);
  });

  it('says why the chosen window could not be captured', async () => {
    const { backend, target } = await setup([approval(T, [extraCall(pick)])]);
    backend.captureWindows.mockResolvedValue([{ id: 3, title: 'Notes', app: 'editor' }]);
    backend.chooseWindow.mockRejectedValueOnce({ code: 'failed', message: 'That window is gone.' });
    await loadWindows(target);
    click(allByTestId(target, 'window-option')[0] as Element);
    click(button(target, 'window-choose'));
    await settle();
    expect(backend.chooseWindow).toHaveBeenCalledWith(T, 'x1', 3);
    expect(byTestId(target, 'extra-error').textContent).toContain('That window is gone.');
    expect(button(target, 'allow').disabled).toBe(true);
  });

  it('shows the whole text a write would put on the clipboard, with its length', async () => {
    const call = extraCall(
      { kind: 'clipboard_write', text_chars: 14000, text_complete: false, choose_window: false },
      { tool: 'clipboard.write', external: { server: 'Galamay', tool: 'clipboard.write', arguments: 'curl example', complete: false, read_only: false, destructive: false } },
    );
    const { target } = await setup([approval(T, [call])]);
    expect(byTestId(target, 'extra-text').textContent).toBe('curl example');
    expect(byTestId(target, 'extra-text-cut').textContent).toContain('Not all of it is shown.');
    expect(byTestId(target, 'extra-size').textContent).toContain('14,000 characters');
  });

  it('claims no length it was not given, and no cut where there is none', async () => {
    const write = extraCall({ kind: 'clipboard_write', text_complete: true, choose_window: false }, { tool: 'clipboard.write' });
    const read = extraCall({ kind: 'clipboard_read', text: 'all of it', text_complete: true, choose_window: false }, { call_id: 'x2' });
    const cut = extraCall({ kind: 'clipboard_read', text: 'a start', text_complete: false, choose_window: false }, { call_id: 'x3' });
    const { target } = await setup([approval(T, [write]), approval('t2', [read]), approval('t3', [cut])]);
    const [w, r, c] = allByTestId(target, 'extra-call') as [HTMLElement, HTMLElement, HTMLElement];
    expect(absent(w, 'extra-text')).toBe(true);
    expect(byTestId(w, 'extra-size').textContent).toContain('0 characters');
    expect(byTestId(r, 'extra-text').textContent).toBe('all of it');
    expect(absent(r, 'extra-text-cut')).toBe(true);
    expect(byTestId(c, 'extra-text-cut').textContent).toContain('Only the start is shown here.');
  });

  it("gives a large picture's size in MB with the decimal mark of the language, and names a window as it is", async () => {
    const image = { mime: 'image/png', data: 'iVBORw0KGgo=', width: 100, height: 50, bytes: 3 * 1024 * 1024 + 512 * 1024, what: 'Editor - Screen 1' };
    const call = extraCall({ kind: 'screen', text_complete: true, choose_window: false, image });
    const before = language();
    try {
      const en = await setup([approval(T, [call])]);
      expect(byTestId(en.target, 'extra-image-facts').textContent).toContain('3.5 MB');
      expect(byTestId<HTMLImageElement>(en.target, 'extra-image').alt).toContain('Editor - Screen 1');
      document.body.replaceChildren();
      setLanguage('de', {}, []);
      const de = await setup([approval(T, [call])]);
      expect(byTestId(de.target, 'extra-image-facts').textContent).toContain('3,5 MB');
    } finally {
      setLanguage(before, {}, []);
    }
  });

  it('shows nothing for a screen call that carries no picture, and nothing at all without a preview', async () => {
    const { target } = await setup([approval(T, [extraCall({ kind: 'screen', text_complete: true, choose_window: false })])]);
    expect(absent(target, 'extra-image')).toBe(true);
    expect(absent(target, 'windows-load')).toBe(true);
    const { app } = await started();
    const bare = render(ExtraCallView, { app, task: T, call: preview(), end: () => undefined });
    expect(bare.target.textContent.trim()).toBe('');
  });
});
