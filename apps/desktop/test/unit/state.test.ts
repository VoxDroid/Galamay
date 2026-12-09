import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AppFailure } from '../../src/lib/backend.ts';
import { AppState, MAX_CARD_PATHS_KEPT, MAX_NOTICES, REFRESH_DELAY_MS } from '../../src/lib/state.svelte.ts';
import { approval, entry, fakeBackend, preview, row, scope, snapshot, started, status } from './helpers.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('AppState start', () => {
  it('subscribes before it loads, so no event is missed', async () => {
    const backend = fakeBackend();
    const order: string[] = [];
    backend.subscribe.mockImplementation(() => {
      order.push('subscribe');
      return Promise.resolve();
    });
    backend.snapshot.mockImplementation(() => {
      order.push('snapshot');
      return Promise.resolve(snapshot());
    });
    const app = new AppState(backend);
    await app.start();
    expect(order).toEqual(['subscribe', 'snapshot']);
    expect(app.ready).toBe(true);
    expect(app.status?.port).toBe(47615);
  });

  it('shows why when the first load fails', async () => {
    const backend = fakeBackend();
    backend.snapshot.mockRejectedValue({ code: 'failed', message: 'The window could not load.' });
    const app = new AppState(backend);
    await app.start();
    expect(app.ready).toBe(false);
    expect(app.loadError).toBe('The window could not load.');
  });

  it('turns unknown rejections into a plain message', () => {
    const f = AppFailure.from(new Error('boom <script>'));
    expect(f.code).toBe('failed');
    expect(f.message).not.toContain('boom');
    expect(AppFailure.from({ code: 'nope', message: 'x' }).code).toBe('failed');
  });

  it('takes start warnings as notices, once each', async () => {
    const { app } = await started(snapshot({ warnings: ['The pairing record was damaged.', 'The pairing record was damaged.'] }));
    expect(app.notices.map((n) => n.text)).toEqual(['The pairing record was damaged.']);
  });
});

describe('events keep the state current', () => {
  it('gathers events and fetches each affected part once', async () => {
    const { app, backend } = await started();
    backend.status.mockClear();
    backend.approvals.mockClear();
    backend.emit({ kind: 'engine', event: { event: 'connection', connected: false } });
    backend.emit({ kind: 'engine', event: { event: 'paired', origin: 'chrome-extension://x' } });
    backend.emit({ kind: 'engine', event: { event: 'approval_pending', task: 't1', tab: 1, calls: [] } });
    expect(backend.status).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
    expect(backend.status).toHaveBeenCalledTimes(1);
    expect(backend.approvals).toHaveBeenCalledTimes(1);
    expect(app.justPaired).toBe('chrome-extension://x');
  });

  it('never goes back to an older answer', async () => {
    const { app, backend } = await started(snapshot({ approvals: [] }));
    let first!: (v: ReturnType<typeof approval>[]) => void;
    backend.approvals
      .mockImplementationOnce(() => new Promise((r) => (first = r)))
      .mockImplementationOnce(() => Promise.resolve([approval('t2', [preview()])]));
    app.invalidate('approvals');
    const a = app.flush();
    app.invalidate('approvals');
    const b = app.flush();
    await b;
    expect(app.approvals.map((p) => p.task)).toEqual(['t2']);
    first([approval('t1', [preview()])]);
    await a;
    expect(app.approvals.map((p) => p.task)).toEqual(['t2']);
  });

  it('reloads everything after missed events', async () => {
    const { backend } = await started();
    backend.snapshot.mockClear();
    backend.emit({ kind: 'resync' });
    await vi.advanceTimersByTimeAsync(1);
    expect(backend.snapshot).toHaveBeenCalledTimes(1);
  });

  it('follows the engine failing and starting again', async () => {
    const { app, backend } = await started();
    backend.emit({ kind: 'engine_state', engine: { state: 'failed', kind: 'ports', message: 'm', detail: 'd' } });
    expect(app.engine.state).toBe('failed');
    backend.snapshot.mockClear();
    backend.emit({ kind: 'engine_state', engine: { state: 'running' } });
    await vi.advanceTimersByTimeAsync(1);
    expect(backend.snapshot).toHaveBeenCalled();
  });

  it('opens Approvals when the notification is clicked, and reads its setting', async () => {
    const { app, backend } = await started(snapshot({ notify_when_hidden: false }));
    expect(app.notifyWhenHidden).toBe(false);
    expect(app.screen).toBe('status');
    backend.emit({ kind: 'show_approvals' });
    expect(app.screen).toBe('approvals');
  });

  it('asks about closing when the window is closed', async () => {
    const { app, backend } = await started();
    backend.emit({ kind: 'close_requested' });
    expect(app.closeAsked).toBe(true);
    await app.answerClose('hide', false);
    expect(backend.answerClose).toHaveBeenCalledWith('hide', false);
    expect(app.closeAsked).toBe(false);
    // Not remembered: the next close asks again.
    expect(app.closeWindow).toBe('ask');
  });

  it('closes the close question on cancel without telling the app anything', async () => {
    const { app, backend } = await started();
    backend.emit({ kind: 'close_requested' });
    app.cancelClose();
    expect(app.closeAsked).toBe(false);
    expect(app.closeWindow).toBe('ask');
    expect(backend.answerClose).not.toHaveBeenCalled();
    expect(backend.setCloseWindow).not.toHaveBeenCalled();
  });

  it('keeps a remembered answer to the close question', async () => {
    const { app, backend } = await started();
    backend.emit({ kind: 'close_requested' });
    await app.answerClose('quit', true);
    expect(backend.answerClose).toHaveBeenCalledWith('quit', true);
    expect(app.closeWindow).toBe('quit');
    backend.emit({ kind: 'close_requested' });
    await app.answerClose('hide', true);
    expect(app.closeWindow).toBe('tray');
  });

  it('leaves the close question open when the answer could not be sent', async () => {
    const { app, backend } = await started();
    backend.emit({ kind: 'close_requested' });
    backend.answerClose.mockRejectedValueOnce({ code: 'failed', message: 'no' });
    const r = await app.answerClose('hide', true);
    expect(r.ok).toBe(false);
    expect(app.closeAsked).toBe(true);
    expect(app.closeWindow).toBe('ask');
  });

  it('reads the start settings from the snapshot and keeps what Windows says', async () => {
    const { app, backend } = await started(snapshot({ start_at_login: true, start_in_tray: true }));
    expect([app.startAtLogin, app.startInTray]).toEqual([true, true]);
    backend.setStartAtLogin.mockResolvedValueOnce(true);
    expect((await app.setStartAtLogin(false)).ok).toBe(true);
    expect(app.startAtLogin).toBe(true);
    expect((await app.setStartInTray(false)).ok).toBe(true);
    expect(app.startInTray).toBe(false);
    backend.setStartInTray.mockRejectedValueOnce({ code: 'failed', message: 'no' });
    expect((await app.setStartInTray(true)).ok).toBe(false);
    expect(app.startInTray).toBe(false);
  });

  it('reads what closing the window does from the snapshot and changes it', async () => {
    const { app, backend } = await started(snapshot({ close_window: 'tray' }));
    expect(app.closeWindow).toBe('tray');
    expect((await app.setCloseWindow('quit')).ok).toBe(true);
    expect(backend.setCloseWindow).toHaveBeenCalledWith('quit');
    expect(app.closeWindow).toBe('quit');
    backend.setCloseWindow.mockRejectedValueOnce({ code: 'failed', message: 'Could not save.' });
    const r = await app.setCloseWindow('ask');
    expect(r.ok).toBe(false);
    expect(app.closeWindow).toBe('quit');
  });

  it('keeps how a code stopped working, unless the user ended it here or it paired', async () => {
    const { app, backend } = await started(snapshot({ status: status({ paired_origin: null }) }));
    const closed = (cause: string, reason: string): void => {
      backend.emit({ kind: 'engine', event: { event: 'pairing_closed', cause, reason } });
    };
    closed('expired', 'The pairing code expired.');
    expect(app.pairingClosed).toEqual({ cause: 'expired', reason: 'The pairing code expired.' });
    await app.startPairing();
    expect(app.pairingClosed).toBeNull();
    // Getting a new code replaces the one on screen.
    await app.startPairing();
    closed('replaced', 'A new code replaced it.');
    expect(app.pairingClosed).toBeNull();
    closed('attempts', 'Five attempts failed.');
    expect(app.pairingClosed).toEqual({ cause: 'attempts', reason: 'Five attempts failed.' });
    await app.cancelPairing();
    closed('cancelled', 'Pairing was cancelled.');
    expect(app.pairingClosed).toBeNull();
    closed('paired', 'An extension paired.');
    expect(app.pairingClosed).toBeNull();
    // A pairing that did not finish: the earlier pairing, if any, stays.
    closed('unfinished', 'The pairing did not finish.');
    expect(app.pairingClosed).toEqual({ cause: 'unfinished', reason: 'The pairing did not finish.' });
    expect(app.justPaired).toBeNull();
    closed('something_new', 'Ended for a new reason.');
    expect(app.pairingClosed).toEqual({ cause: 'something_new', reason: 'Ended for a new reason.' });
  });

  it('turns warnings and ignored replies into notices, keeping the newest', async () => {
    const { app, backend } = await started();
    for (let i = 0; i < MAX_NOTICES + 5; i++) {
      backend.emit({ kind: 'engine', event: { event: 'warning', message: `w${String(i)}` } });
    }
    expect(app.notices).toHaveLength(MAX_NOTICES);
    expect(app.notices.at(-1)?.text).toBe(`w${String(MAX_NOTICES + 4)}`);
    backend.emit({ kind: 'engine', event: { event: 'reply_ignored', tab: 1, turn: 3, reason: 'it was cut off' } });
    expect(app.notices.at(-1)?.text).toContain('it was cut off');
    const id = app.notices[0]?.id ?? -1;
    app.dismissNotice(id);
    expect(app.notices.some((n) => n.id === id)).toBe(false);
  });

  it('refreshes the steps of an open task when its cards change', async () => {
    const { app, backend } = await started(snapshot({ history: [row()] }));
    await app.openTask('t0000000000000001');
    expect(backend.journal).toHaveBeenCalledTimes(1);
    backend.journal.mockResolvedValueOnce([entry({ status: 'undone' })]);
    backend.emit({ kind: 'engine', event: { event: 'cards', task: 't0000000000000001', tab: 1, cards: [] } });
    await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
    expect(backend.journal).toHaveBeenCalledTimes(2);
    expect(app.journals['t0000000000000001']?.[0]?.status).toBe('undone');
    app.closeTask('t0000000000000001');
    backend.emit({ kind: 'engine', event: { event: 'cards', task: 't0000000000000001', tab: 1, cards: [] } });
    await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
    expect(backend.journal).toHaveBeenCalledTimes(2);
  });

  it("keeps the paths of each call's card, and only the newest cards", async () => {
    const { app, backend } = await started(snapshot({ history: [row()] }));
    const card = (n: number, paths: string[] | null = null) => ({ id: `t1:${String(n)}:c${String(n)}`, call_id: `c${String(n)}`, summary: 's', paths });
    backend.emit({ kind: 'engine', event: { event: 'cards', task: 't1', tab: 1, cards: [card(1), card(2, ['C:/a.txt', 'C:/b.txt']), card(3, null)] } });
    expect(app.stepPaths('t1', 2, 'c2')).toEqual(['C:/a.txt', 'C:/b.txt']);
    expect(app.stepPaths('t1', 1, 'c1')).toEqual([]);
    expect(app.stepPaths('t1', 3, 'c3')).toEqual([]);
    const many = Array.from({ length: MAX_CARD_PATHS_KEPT + 5 }, (_, i) => card(i + 10, [`C:/f${String(i)}`]));
    backend.emit({ kind: 'engine', event: { event: 'cards', task: 't1', tab: 1, cards: many } });
    expect(Object.keys(app.cardPaths)).toHaveLength(MAX_CARD_PATHS_KEPT);
    expect(app.stepPaths('t1', 2, 'c2')).toEqual([]);
    expect(app.stepPaths('t1', MAX_CARD_PATHS_KEPT + 14, `c${String(MAX_CARD_PATHS_KEPT + 14)}`)).toEqual([`C:/f${String(MAX_CARD_PATHS_KEPT + 4)}`]);
  });

  it('records a journal that cannot be read', async () => {
    const { app, backend } = await started();
    backend.journal.mockRejectedValueOnce({ code: 'refused', message: 'The journal is locked.' });
    await app.openTask('t1');
    expect(app.journalErrors['t1']).toBe('The journal is locked.');
    await app.openTask('t1');
    expect(app.journalErrors['t1']).toBeUndefined();
  });
});

describe('approvals', () => {
  it('sends the calls exactly as they were shown', async () => {
    const p = preview();
    const { app, backend } = await started(snapshot({ approvals: [approval('t1', [p])] }));
    const r = await app.decide('t1', [p], true, 'once');
    expect(r.ok).toBe(true);
    expect(backend.decide).toHaveBeenCalledWith({ task: 't1', calls: [p], allow: true, remember: 'once' });
  });

  it('refuses a second answer for the same task while one is in flight', async () => {
    const p = preview();
    const { app, backend } = await started(snapshot({ approvals: [approval('t1', [p])] }));
    let release!: () => void;
    backend.decide.mockImplementationOnce(() => new Promise<void>((r) => (release = r)));
    const first = app.decide('t1', [p], true, 'once');
    const second = await app.decide('t1', [p], true, 'once');
    expect(second.ok).toBe(false);
    expect(backend.decide).toHaveBeenCalledTimes(1);
    release();
    expect((await first).ok).toBe(true);
  });

  it('says when a request it was showing stopped waiting without an answer from here', async () => {
    const p = preview();
    const { app, backend } = await started(snapshot({ approvals: [approval('t1', [p])] }));
    app.screen = 'approvals';
    backend.approvals.mockResolvedValueOnce([approval('t1', [preview({ summary: 'Something else' })])]);
    app.invalidate('approvals');
    await app.flush();
    expect(app.withdrawn).toMatch(/no longer waiting/);
  });

  it('does not call an answered request withdrawn', async () => {
    const p = preview();
    const { app, backend } = await started(snapshot({ approvals: [approval('t1', [p])] }));
    app.screen = 'approvals';
    backend.approvals.mockResolvedValue([]);
    await app.decide('t1', [p], true, 'once');
    expect(app.withdrawn).toBeNull();
    expect(app.approvals).toEqual([]);
  });

  it('passes on "changed" so the card can say so', async () => {
    const p = preview();
    const { app, backend } = await started(snapshot({ approvals: [approval('t1', [p])] }));
    backend.decide.mockRejectedValueOnce({ code: 'changed', message: 'This request is no longer waiting.' });
    const r = await app.decide('t1', [p], true, 'once');
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error.code).toBe('changed');
    expect(backend.approvals).toHaveBeenCalled();
  });

  it('marks the new version of a changed call, and forgets it when that is answered', async () => {
    const p = preview();
    const next = preview({ summary: 'Move report.pdf somewhere else' });
    const other = preview({ call_id: 'c2' });
    const { app, backend } = await started(snapshot({ approvals: [approval('t1', [p, other])] }));
    app.screen = 'approvals';
    backend.decide.mockRejectedValueOnce({ code: 'changed', message: 'This request changed; nothing was decided.' });
    backend.approvals.mockResolvedValue([approval('t1', [next, other])]);
    await app.decide('t1', [p], true, 'once');
    expect(app.changedNote('t1', 'c1')).toBe('This request changed; nothing was decided.');
    expect(app.changedNote('t1', 'c2')).toBeNull();
    expect(app.withdrawn).toBeNull();
    backend.approvals.mockResolvedValue([approval('t1', [other])]);
    await app.decide('t1', [next], true, 'once');
    expect(app.changedNote('t1', 'c1')).toBeNull();
  });

  it('tells a changed preview from an unchanged one by its token alone', async () => {
    const p = preview();
    const { app, backend } = await started(snapshot({ approvals: [approval('t1', [p])] }));
    app.screen = 'approvals';
    // Same fields, same token: the same request, nothing said.
    backend.approvals.mockResolvedValueOnce([approval('t1', [{ ...p }])]);
    app.invalidate('approvals');
    await app.flush();
    expect(app.withdrawn).toBeNull();
    // Same fields shown, but the engine's token differs: a new request.
    backend.approvals.mockResolvedValueOnce([approval('t1', [{ ...p, preview: 'B'.repeat(43) }])]);
    app.invalidate('approvals');
    await app.flush();
    expect(app.withdrawn).toMatch(/no longer waiting/);
  });

  it('counts waiting calls across tasks', async () => {
    const { app } = await started(
      snapshot({ approvals: [approval('t1', [preview(), preview({ call_id: 'c2' })]), approval('t2', [preview()])] }),
    );
    expect(app.waitingCount).toBe(3);
  });
});

describe('actions', () => {
  it('shows a pairing code and drops it when it runs out', async () => {
    const { app, backend } = await started(snapshot({ status: status({ paired_origin: null }) }));
    await app.startPairing();
    expect(app.status?.pairing?.code).toBe('482913');
    app.pairingExpired();
    expect(app.status?.pairing).toBeNull();
    expect(app.pairingClosed?.cause).toBe('expired');
    expect(backend.startPairing).toHaveBeenCalledTimes(1);
  });

  it('unpairs once for rapid clicks', async () => {
    const { app, backend } = await started();
    let release!: () => void;
    backend.unpair.mockImplementationOnce(() => new Promise<boolean>((r) => (release = () => r(true))));
    const results = [app.unpair(), app.unpair(), app.unpair()];
    release();
    const done = await Promise.all(results);
    expect(done.filter((r) => r.ok)).toHaveLength(1);
    expect(backend.unpair).toHaveBeenCalledTimes(1);
  });

  it('undoes once for rapid clicks and keeps the report', async () => {
    const { app, backend } = await started(snapshot({ history: [row()] }));
    const results = await Promise.all([app.undo('t0000000000000001', null), app.undo('t0000000000000001', null)]);
    expect(results.filter((r) => r.ok)).toHaveLength(1);
    expect(backend.undo).toHaveBeenCalledTimes(1);
    expect(app.undoReports['t0000000000000001']?.restored).toBe(1);
    expect(app.journals['t0000000000000001']?.[0]?.status).toBe('undone');
  });

  it('refreshes folders after a change, even a failed one', async () => {
    const { app, backend } = await started(snapshot({ scopes: [scope()] }));
    backend.setFolderAccess.mockRejectedValueOnce({ code: 'refused', message: 'This folder is no longer there.' });
    backend.scopes.mockClear();
    const r = await app.setFolderAccess('C:/Users/me/Downloads', 'read_write');
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error.message).toBe('This folder is no longer there.');
    expect(backend.scopes).toHaveBeenCalledTimes(1);
  });

  it('retries a failed start', async () => {
    const { app, backend } = await started(
      snapshot({ engine: { state: 'failed', kind: 'ports', message: 'm', detail: 'd' }, status: null }),
    );
    expect(app.engine.state).toBe('failed');
    backend.snapshot.mockResolvedValue(snapshot());
    await app.retryStart();
    expect(app.engine.state).toBe('running');
    expect(app.status?.port).toBe(47615);
  });

  it('reports a picker that is already open as busy, not as an error', async () => {
    const { app, backend } = await started();
    backend.pickFolder.mockRejectedValueOnce({ code: 'busy', message: 'The folder picker is already open.' });
    const r = await app.pickFolder();
    expect(r.path).toBeNull();
    expect(r.error?.code).toBe('busy');
  });
});
