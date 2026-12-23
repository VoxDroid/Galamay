// The pieces the screens are built of, in the shapes their screens seldom
// meet: what a call would hand the AI, long and hidden text, host names, a
// running call being stopped, one step being undone, a page check, and the
// question before the approval mode is raised.
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import Alert from '../../src/lib/components/Alert.svelte';
import CommandView from '../../src/lib/components/CommandView.svelte';
import Confirm from '../../src/lib/components/Confirm.svelte';
import ContentView from '../../src/lib/components/ContentView.svelte';
import ExtraCallView from '../../src/lib/components/ExtraCallView.svelte';
import HostName from '../../src/lib/components/HostName.svelte';
import InstructionUseView from '../../src/lib/components/InstructionUseView.svelte';
import LiveLine from '../../src/lib/components/LiveLine.svelte';
import ModeLine from '../../src/lib/components/ModeLine.svelte';
import SafeText from '../../src/lib/components/SafeText.svelte';
import SiteCheck from '../../src/lib/components/SiteCheck.svelte';
import ModeConfirm from '../../src/screens/ModeConfirm.svelte';
import StepCard from '../../src/screens/StepCard.svelte';
import UndoReportView from '../../src/screens/UndoReportView.svelte';
import { INSTRUCTION_WORDS, SITE_CHECK_WORDS } from '../../src/lib/text.ts';
import type { Card, ExtraPreview } from '../../src/lib/types.ts';
import { approval, buttonByText, byTestId, chatLabel, click, entry, preview, probe, render, row, settle, snapshot, started } from './helpers.ts';

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
const words = (el: Element): string => el.textContent.replace(/\s+/g, ' ').trim();
const nothing = (): object => ({});

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

afterEach(() => {
  vi.useRealTimers();
});

const extra = (over: Partial<ExtraPreview> = {}): ExtraPreview => ({ kind: 'screen', text_complete: true, choose_window: false, ...over });

async function extraCall(e: ExtraPreview, more: Parameters<typeof preview>[0] = {}) {
  const s = await started();
  const shown = render(ExtraCallView, { app: s.app, task: 't1', call: preview({ extra: e, ...more }), end: nothing });
  await settle();
  return { ...s, ...shown };
}

describe('A screenshot the AI asks for', () => {
  it('shows the picture that will be sent, its size and what it is of', async () => {
    const { target } = await extraCall(extra({ image: { mime: 'image/png', data: 'AAAA', width: 800, height: 600, bytes: 100, what: 'Screen 1' } }));
    expect(byTestId(target, 'extra-image').getAttribute('src')).toBe('data:image/png;base64,AAAA');
    expect(words(byTestId(target, 'extra-image-facts'))).toBe('Screen 1: 800 by 600 pixels, 1 KB.');
  });

  it('gives a large one in megabytes, with a window named as its program named it', async () => {
    const { target } = await extraCall(extra({ image: { mime: 'image/png', data: 'AAAA', width: 4000, height: 2000, bytes: 3 * 1024 * 1024, what: 'Notes <b>x</b>' } }));
    expect(words(byTestId(target, 'extra-image-facts'))).toBe('Notes <b>x</b>: 4000 by 2000 pixels, 3.0 MB.');
    expect(target.querySelector('b')).toBeNull();
  });

  it('lists the windows only on request, and allows none until one is chosen', async () => {
    const { target, backend } = await extraCall(extra({ choose_window: true }));
    backend.captureWindows.mockResolvedValue([{ id: 7, app: 'Editor', title: 'notes.txt' }]);
    expect(backend.captureWindows).not.toHaveBeenCalled();
    await press(byTestId(target, 'windows-load'));
    const use = byTestId<HTMLButtonElement>(target, 'window-choose');
    expect(use.disabled).toBe(true);
    await press(byTestId(target, 'window-option'));
    backend.chooseWindow.mockRejectedValueOnce({ code: 'failed', message: 'That window is gone.' });
    await press(use);
    expect(backend.chooseWindow).toHaveBeenCalledWith('t1', 'c1', 7);
    expect(byTestId(target, 'extra-error').textContent).toContain('That window is gone.');
    await press(buttonByText(byTestId(target, 'extra-error'), 'Dismiss'));
    expect(absent(target, 'extra-error')).toBe(true);
  });

  it('says when there is no window, and why the list could not be read', async () => {
    const empty = await extraCall(extra({ choose_window: true }));
    empty.backend.captureWindows.mockResolvedValue([]);
    await press(byTestId(empty.target, 'windows-load'));
    expect(absent(empty.target, 'windows-none')).toBe(false);

    const failed = await extraCall(extra({ choose_window: true }));
    failed.backend.captureWindows.mockRejectedValueOnce(new Error('No screen to look at.'));
    await press(byTestId(failed.target, 'windows-load'));
    expect(byTestId(failed.target, 'extra-error').textContent).toContain('No screen to look at.');
    failed.backend.captureWindows.mockRejectedValueOnce('no');
    await press(byTestId(failed.target, 'windows-load'));
    expect(byTestId(failed.target, 'extra-error').textContent).toContain('The windows could not be listed.');
  });
});

describe('Text the AI would read from or put on the clipboard', () => {
  it('is all shown with its length when it is complete', async () => {
    const { target } = await extraCall(extra({ kind: 'clipboard_write', text_chars: 5 }), {
      external: { server: 'clipboard', tool: 'write', arguments: 'hello', complete: true, read_only: false, destructive: false },
    });
    expect(byTestId(target, 'extra-text').textContent).toBe('hello');
    expect(absent(target, 'extra-text-cut')).toBe(true);
    expect(words(byTestId(target, 'extra-size'))).toBe('5 characters in all.');
  });

  it('is called empty when the clipboard holds no text, and nothing is shown for a call without any of it', async () => {
    const { target } = await extraCall(extra({ kind: 'clipboard_read' }));
    expect(absent(target, 'extra-empty')).toBe(false);
    const s = await started();
    const plain = render(ExtraCallView, { app: s.app, task: 't1', call: preview(), end: nothing });
    expect(absent(plain.target, 'extra-call')).toBe(true);
  });
});

describe('What a call writes', () => {
  it('says so when there is no line to show, and when not all is shown', () => {
    const { target } = render(ContentView, { content: { kind: 'summary', lines: [], added: 0, removed: 0, complete: false } });
    expect(words(target)).toContain('What is written');
    expect(absent(target, 'content-none')).toBe(false);
    expect(absent(target, 'content-incomplete')).toBe(false);
  });

  it('numbers each line by where it is, and leaves a gap unnumbered', () => {
    const { target } = render(ContentView, {
      content: { kind: 'diff', added: 1, removed: 1, complete: true, lines: [{ op: 'del', old: 4, text: 'was' }, { op: 'gap', text: '10 lines' }, { op: 'add', text: 'is' }] },
    });
    expect([...target.querySelectorAll('li.ln .num')].map((n) => n.textContent)).toEqual(['4', '']);
    expect(words(target)).toContain('1 line added, 1 line removed');
  });
});

describe('Text typed into a running program', () => {
  const command = { program: 'node', args: [], background: false, wait_secs: 90, at_limit: 'stop' as const, input: 'p1' };

  it('says how many lines it is, so lines out of sight are not missed', () => {
    const one = render(CommandView, { command: { ...command, line: 'yes' }, folder: null });
    expect([...one.target.querySelectorAll('dt')].map((d) => d.textContent)).toContain('Text');
    const three = render(CommandView, { command: { ...command, line: 'a\nb\nc' }, folder: null });
    expect([...three.target.querySelectorAll('dt')].map((d) => d.textContent)).toContain('Text, 3 lines');
    expect(absent(three.target, 'command-folder')).toBe(true);
  });
});

describe('A host name', () => {
  it.each([
    ['a.b.login.example.com:8443', 'a.b.', 'login.example.com:8443'],
    ['localhost', '', 'localhost'],
    ['192.168.100.200', '', '192.168.100.200'],
    ['[::1]:8080', '', '[::1]:8080'],
    ['deep.under.example.com.', 'deep.', 'under.example.com.'],
  ])('sets its end apart and keeps all of it: %s', (value, lead, last) => {
    const { target, destroy } = render(HostName, { value });
    expect(target.textContent).toBe(`${lead}${last}`);
    expect(target.querySelector('.end')?.textContent).toBe(last);
    destroy();
  });
});

describe('Long text from a chat', () => {
  it('is cut, shown whole on request and cut again', async () => {
    const { target } = render(SafeText, { value: 'abcdefghij', max: 5 });
    expect(target.textContent).toContain('abcd\u{2026}');
    await press(buttonByText(target, 'Show all 10 characters'));
    expect(target.textContent).toContain('abcdefghij');
    await press(buttonByText(target, 'Show less'));
    expect(target.textContent).not.toContain('abcdefghij');
  });
});

describe('What a chat was given at its start', () => {
  it('says of each file that it was cut or had keys taken out', () => {
    const { target } = render(InstructionUseView, {
      use: { chat: chatLabel(), files: [{ path: '/w/a.md', user_wide: true, chars: 1, cut: true, masked: 2 }], skipped: ['b.md is too large'], skills: 2 },
    });
    const line = words(byTestId(target, 'instruction-use-file'));
    expect(line).toContain(INSTRUCTION_WORDS.userWide);
    expect(line).toContain(`1 character${INSTRUCTION_WORDS.cut}${INSTRUCTION_WORDS.masked(2)}`.replace(/\s+/g, ' ').trim());
    expect(words(byTestId(target, 'instruction-use-skipped'))).toBe('b.md is too large');
    expect(absent(target, 'instruction-use-skills')).toBe(false);
  });
});

describe('A notice without a sentence', () => {
  it('still says what kind it is', () => {
    const { target } = render(Alert, { kind: 'failed', testid: 'a' });
    expect(words(byTestId(target, 'a'))).toBe('Not done.');
  });
});

describe('A question in place', () => {
  it('is not left by Escape while the answer is being carried out', () => {
    const no = vi.fn();
    const other = vi.fn();
    const { target } = render(Confirm, { question: 'Go on?', confirmLabel: 'Yes', busy: true, onconfirm: vi.fn(), oncancel: no, otherLabel: 'Half', onother: other });
    target.querySelector('button')?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(no).not.toHaveBeenCalled();
    expect([...target.querySelectorAll('button')].map((b) => b.disabled)).toEqual([true, true, true]);
    expect(target.querySelector('[data-testid]')).toBeNull();
  });
});

describe('The mode in force', () => {
  it('is not named while it is not known', async () => {
    const { app } = await started();
    app.status = null;
    const { target } = render(ModeLine, { app });
    expect(absent(target, 'mode-line')).toBe(true);
  });
});

const T = 't0000000000000001';
const call = (over: Partial<Card> = {}): Card => ({ id: `${T}:1:c1`, call_id: 'c1', tool: 'mcp.notes.add', summary: 'Add a note', status: 'running', ...over });

async function live(over: Parameters<typeof row>[0] = {}, cards: Card[] = []) {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'Date'] });
  vi.setSystemTime(100_000);
  const s = await started();
  s.app.runningCalls = cards.length > 0 ? { [T]: cards } : {};
  const shown = render(LiveLine, { app: s.app, row: row({ state: 'running', live: true, ...over }) });
  await settle();
  return { ...s, ...shown };
}

describe('What an open task is doing', () => {
  it('says it is paused, with the reason when there is one', async () => {
    const bare = await live({ state: 'paused', reason: null });
    expect(byTestId(bare.target, 'live-activity').textContent).toBe('This task is paused.');
    expect(absent(bare.target, 'live-spinner')).toBe(true);
    const told = await live({ state: 'paused', reason: 'The chat was closed.' });
    expect(byTestId(told.target, 'live-activity').textContent).toBe('The chat was closed.');
  });

  it('turns no wheel while it waits for someone', async () => {
    for (const kind of ['waiting_approval', 'waiting_chat'] as const) {
      const { target } = await live({ activity: { kind, text: 'Waiting.' } });
      expect(absent(target, 'live-spinner')).toBe(true);
      expect(byTestId(target, 'live-line').dataset['kind']).toBe(kind);
    }
  });

  it('shows how far a call is, and that Galamay has stopped waiting for it', async () => {
    const { target } = await live({}, [call({ started_at: 90_000, ends_at: 101_000, progress: { done: 30, total: 20, message: 'page <i>3</i>' } })]);
    expect(words(byTestId(target, 'live-elapsed'))).toBe('running for 10 s');
    expect(words(byTestId(target, 'live-left'))).toBe('Galamay stops waiting for it in 1 s');
    expect(byTestId(target, 'live-bar').getAttribute('aria-valuenow')).toBe('20');
    expect(words(byTestId(target, 'live-progress'))).toContain('The server says: page <i>3</i>');
    vi.advanceTimersByTime(2000);
    flushSync();
    expect(words(byTestId(target, 'live-left'))).toBe('Galamay stops waiting for it now');
  });

  it('shows no bar for progress without a total, and offers no stop for a call of its own', async () => {
    const { target } = await live({}, [call({ tool: 'fs.read', progress: { done: 3 } })]);
    expect(absent(target, 'live-bar')).toBe(true);
    expect(absent(target, 'call-stop')).toBe(true);
  });

  it('stops one call only after the question, and says when that did not work', async () => {
    const { target, backend } = await live({}, [call()]);
    await press(byTestId(target, 'call-stop'));
    await press(buttonByText(byTestId(target, 'call-stop-confirm'), 'Cancel'));
    expect(backend.stopCall).not.toHaveBeenCalled();
    backend.stopCall.mockRejectedValueOnce({ code: 'failed', message: 'The server did not answer.' });
    await press(byTestId(target, 'call-stop'));
    await press(byTestId(target, 'call-stop-confirm-yes'));
    expect(backend.stopCall).toHaveBeenCalledWith(T, 'c1');
    expect(byTestId(target, 'live-error').textContent).toContain('The server did not answer.');
    await press(buttonByText(byTestId(target, 'live-error'), 'Dismiss'));
    expect(absent(target, 'live-error')).toBe(true);
    expect(byTestId<HTMLButtonElement>(target, 'call-stop').disabled).toBe(false);
  });
});

describe('One step of a task', () => {
  it('keeps the changes when the question is answered with no', async () => {
    const undo = vi.fn();
    const { target } = render(StepCard, { entry: entry(), busy: false, onundo: undo });
    await press(byTestId(target, 'undo-step'));
    await press(buttonByText(byTestId(target, 'undo-step-confirm'), 'Keep the changes'));
    expect(undo).not.toHaveBeenCalled();
    expect(absent(target, 'undo-step-confirm')).toBe(true);
  });

  it('shows what a connected server wrote as it wrote it, and no empty list of paths', () => {
    const { target } = render(StepCard, { entry: entry({ tool: 'mcp.notes.add', paths: [], note: 'Saved.' }), busy: false, onundo: vi.fn() });
    expect(words(target)).toContain('Saved.');
    expect(target.querySelector('.paths')).toBeNull();
  });
});

describe('The report of an undo', () => {
  it('says when there was nothing left to undo', () => {
    const { target } = render(UndoReportView, { report: { task: T, restored: 0, failed: [] } });
    expect(words(byTestId(target, 'undo-restored'))).toBe('There was nothing left to undo.');
    expect(absent(target, 'undo-failed')).toBe(true);
  });
});

describe("The check of a site's page", () => {
  async function check(tab: number | null = 1) {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const s = await started(snapshot());
    const shown = render(SiteCheck, { app: s.app, tab, place: 'detail' });
    await settle();
    return { ...s, ...shown };
  }

  it('says that no answer came, and takes the word away after a while', async () => {
    const { target, backend } = await check();
    backend.probeChat.mockResolvedValue(null);
    await press(byTestId(target, 'site-check-run'));
    expect(byTestId(target, 'site-check-answer').textContent).toBe(SITE_CHECK_WORDS.noAnswer);
    vi.advanceTimersByTime(30_000);
    flushSync();
    expect(absent(target, 'site-check-answer')).toBe(true);
  });

  it('says why it could not ask, and lets the reason be put away', async () => {
    const { target, backend } = await check();
    backend.probeChat.mockRejectedValueOnce({ code: 'failed', message: 'The browser is not connected.' });
    await press(byTestId(target, 'site-check-run'));
    expect(byTestId(target, 'site-check-error').textContent).toContain('The browser is not connected.');
    expect(byTestId<HTMLButtonElement>(target, 'site-check-run').disabled).toBe(false);
    await press(buttonByText(byTestId(target, 'site-check-error'), 'Dismiss'));
    expect(absent(target, 'site-check-error')).toBe(true);
  });

  it('asks nothing for a chat without a tab, and shows nothing for a connected program', async () => {
    expect(absent((await check(null)).target, 'site-check')).toBe(true);
    expect(absent((await check(-2)).target, 'site-check')).toBe(true);
  });

  it('asks only once while it is asking', async () => {
    const { target, backend, app } = await check();
    backend.probeChat.mockImplementation(() => new Promise(() => undefined));
    await press(byTestId(target, 'site-check-run'));
    expect(byTestId<HTMLButtonElement>(target, 'site-check-run').disabled).toBe(true);
    expect(byTestId(target, 'site-check-checking').textContent).toBe(SITE_CHECK_WORDS.checking);
    expect(await app.checkSite(1)).toMatchObject({ ok: false, error: { code: 'busy' } });
    expect(backend.probeChat).toHaveBeenCalledTimes(1);
  });

  it('says the page looks wrong again when the new check agrees', async () => {
    const { target, backend, app } = await check();
    app.probes = { 1: probe({ ok: false }) };
    flushSync();
    backend.probeChat.mockResolvedValue(probe({ ok: false }));
    await press(byTestId(target, 'site-check-run'));
    expect(absent(target, 'site-check-warning')).toBe(false);
    expect(absent(target, 'site-check-answer')).toBe(true);
  });
});

describe('The question before the mode is raised', () => {
  const two = [approval(T, [preview(), preview({ call_id: 'c2' })])];

  async function ask(approvals = two, willRun: number | Error = 0) {
    const s = await started(snapshot({ approvals }));
    if (typeof willRun === 'number') s.backend.modeWouldRun.mockResolvedValue(willRun);
    else s.backend.modeWouldRun.mockRejectedValue(willRun);
    const onclose = vi.fn();
    const shown = render(ModeConfirm, { app: s.app, to: 'bypass', onclose });
    await settle();
    return { ...s, ...shown, onclose };
  }

  const waiting = (t: ParentNode): string => words(byTestId(t, 'mode-confirm-waiting'));

  it('says how many of the waiting changes would run at once', async () => {
    expect(waiting((await ask(two, 0)).target)).toContain('None of them will run without asking');
    expect(waiting((await ask(two, 1)).target)).toContain('1 of them will run at once');
    expect(waiting((await ask(two, 2)).target)).toContain('All of them will run at once');
    expect(waiting((await ask([approval(T, [preview()])], 1)).target)).toContain('It will run at once');
    expect(waiting((await ask(two, new Error('no'))).target)).toContain('Those Bypass lets go ahead will run at once');
  });

  it('changes nothing on Escape, and says why when the raise fails', async () => {
    const { target, backend, onclose } = await ask([]);
    expect(absent(target, 'mode-confirm-waiting')).toBe(true);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    expect(onclose).not.toHaveBeenCalled();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(onclose).toHaveBeenCalledWith(false);
    expect(backend.setMode).not.toHaveBeenCalled();
    backend.setMode.mockRejectedValueOnce({ code: 'failed', message: 'The mode was not changed.' });
    await press(byTestId(target, 'mode-confirm-yes'));
    expect(byTestId(target, 'mode-confirm-error').textContent).toContain('The mode was not changed.');
    expect(byTestId<HTMLButtonElement>(target, 'mode-confirm-yes').disabled).toBe(false);
  });

  it('cannot be left while the mode is being raised', async () => {
    const { target, backend, onclose } = await ask([]);
    backend.setMode.mockImplementation(() => new Promise(() => undefined));
    await press(byTestId(target, 'mode-confirm-yes'));
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    click(byTestId(target, 'mode-confirm-cancel'));
    expect(onclose).not.toHaveBeenCalled();
  });
  it('counts again when another change arrives while it is open', async () => {
    const { target, backend, app } = await ask([approval(T, [preview()])], 0);
    expect(waiting(target)).toContain('None of them will run without asking');
    backend.modeWouldRun.mockResolvedValue(1);
    app.approvals = two;
    flushSync();
    await settle();
    expect(waiting(target)).toContain('1 of them will run at once');
  });

  it('does not take a count that comes late for the changes that wait now', async () => {
    const { target, backend, app } = await ask([approval(T, [preview()])], 0);
    let late: (n: number) => void = () => undefined;
    backend.modeWouldRun.mockImplementationOnce(() => new Promise<number>((done) => (late = done)));
    app.approvals = [...two];
    flushSync();
    backend.modeWouldRun.mockResolvedValue(2);
    app.approvals = [...two];
    flushSync();
    await settle();
    late(0);
    await settle();
    expect(waiting(target)).toContain('All of them will run at once');
  });
});

describe('Parts that are left out when there is nothing to say', () => {
  it('a risk without a reason, and a chat given no files', () => {
    const command = { program: 'rm', args: [], line: 'rm', background: false, wait_secs: 200, at_limit: 'stop' as const, class: 'dangerous' as const };
    const shown = render(CommandView, { command, folder: '/w' });
    expect(absent(shown.target, 'command-class')).toBe(false);
    expect(absent(shown.target, 'command-class-why')).toBe(true);
    expect(words(byTestId(shown.target, 'command-how'))).toContain('3 minutes 20 seconds');
    const use = render(InstructionUseView, { use: { chat: chatLabel(), files: [], skipped: [], skills: 1 } });
    expect(use.target.querySelector('ul')).toBeNull();
  });
});
