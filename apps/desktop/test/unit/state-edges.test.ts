// The window's state at its edges: news that arrives out of order, events while
// a question is open, actions the app refuses, and settings changed while the
// engine does not run.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setLanguage } from '../../src/generated/i18n/tr.ts';
import { AppState, REFRESH_DELAY_MS, type Result } from '../../src/lib/state.svelte.ts';
import type { Card, Snapshot, UiEvent, EngineEvent } from '../../src/lib/types.ts';
import { approval, fakeBackend, preview, proc, row, scope, serverStatus, snapshot, started, status, toolServerView, type FakeBackend } from './helpers.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  setLanguage('en', {}, []);
});

const refused = (message = 'Not possible now.'): { code: string; message: string } => ({ code: 'refused', message });
const engineSays = (backend: FakeBackend, event: EngineEvent): void => {
  backend.emit({ kind: 'engine', event });
};
const later = async (): Promise<void> => {
  await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
};
const messageOf = (r: Result | { ok: boolean; error?: Error }): string | null => (r.ok ? null : ((r as { error?: Error }).error?.message ?? null));

function held<T>(): { promise: Promise<T>; give: (v: T) => void; fail: (e: unknown) => void } {
  let give!: (v: T) => void;
  let fail!: (e: unknown) => void;
  const promise = new Promise<T>((ok, no) => {
    give = ok;
    fail = no;
  });
  return { promise, give, fail };
}

describe('news that arrives while everything is loading', () => {
  it('is never overwritten by the older snapshot', async () => {
    const { app, backend } = await started();
    const slow = held<Snapshot>();
    backend.snapshot.mockReturnValueOnce(slow.promise);
    const loading = app.reload();

    // Newer news than the snapshot holds, fetched while it is still on its way.
    backend.status.mockResolvedValue(status({ port: 50000 }));
    backend.scopes.mockResolvedValue([scope({ path: 'C:/new' })]);
    backend.approvals.mockResolvedValue([approval('new', [preview()])]);
    backend.history.mockResolvedValue([row({ task: 'new' })]);
    backend.processes.mockResolvedValue([proc({ id: 'new' })]);
    backend.todoLists.mockResolvedValue([{ chat: { chat: 'new' }, items: [] }]);
    backend.instructionUses.mockResolvedValue([{ chat: { chat: 'new' } } as never]);
    backend.chatAccess.mockResolvedValue([{ chat: { chat: 'new' }, access: 'full', own: false, plan: false, open: true }]);
    backend.watches.mockResolvedValue([{ id: 'new' } as never]);
    backend.toolServer.mockResolvedValue(toolServerView({ enabled: true, url: 'http://127.0.0.1:1/mcp' }));
    app.invalidate('status', 'scopes', 'approvals', 'history', 'processes', 'todos', 'uses', 'access', 'watches', 'tools');
    await app.flush();

    slow.give(snapshot({ status: status({ port: 40000 }), scopes: [scope({ path: 'C:/old' })], history: [row({ task: 'old' })] }));
    await loading;
    expect(app.status?.port).toBe(50000);
    expect(app.scopes.map((s) => s.path)).toEqual(['C:/new']);
    expect(app.approvals.map((p) => p.task)).toEqual(['new']);
    expect(app.history.map((h) => h.task)).toEqual(['new']);
    expect(app.processes.map((p) => p.id)).toEqual(['new']);
    expect(app.todoLists).toHaveLength(1);
    expect(app.instructionUses).toHaveLength(1);
    expect(app.chatAccess.map((c) => c.chat.chat)).toEqual(['new']);
    expect(app.watches).toHaveLength(1);
    expect(app.toolServer?.enabled).toBe(true);
  });

  it('keeps a call that started or ended meanwhile as the event left it', async () => {
    const { app, backend } = await started();
    const card = (id: string, state: 'running' | 'done'): Card => ({ id, call_id: id, summary: id, status: state });
    engineSays(backend, { event: 'cards', task: 't0', tab: 1, cards: [card('old', 'running')] });
    const slow = held<Snapshot>();
    backend.snapshot.mockReturnValueOnce(slow.promise);
    const loading = app.reload();
    // While the snapshot is read: one call starts in a task it does not list.
    engineSays(backend, { event: 'cards', task: 't2', tab: 1, cards: [card('c2', 'running')] });
    slow.give(snapshot({ running_calls: { t1: [card('c1', 'running')] } }));
    await loading;
    expect(Object.keys(app.runningCalls).sort()).toEqual(['t1', 't2']);
  });

  it("starts the pairing countdown when a code appears that was asked for elsewhere", async () => {
    const { app, backend } = await started(snapshot({ status: status({ paired_origin: null }) }));
    vi.advanceTimersByTime(5_000);
    const before = performance.now();
    backend.status.mockResolvedValue(status({ paired_origin: null, pairing: { code: '111111', expires_in_ms: 1000, lifetime_ms: 1000 } }));
    engineSays(backend, { event: 'pairing_opened', expires_in_secs: 1 });
    await later();
    expect(app.pairingAt).toBeGreaterThanOrEqual(before);
    const at = app.pairingAt;
    // The same code again does not start the countdown over.
    vi.advanceTimersByTime(500);
    app.invalidate('status');
    await app.flush();
    expect(app.pairingAt).toBe(at);
  });

  it('loads the tool servers and the sites again with everything else, once they were shown', async () => {
    const { app, backend } = await started();
    expect(backend.mcpServers).not.toHaveBeenCalled();
    engineSays(backend, { event: 'servers_changed' });
    engineSays(backend, { event: 'chats_changed' });
    expect(backend.mcpServers).not.toHaveBeenCalled();
    expect(backend.sitesOverview).not.toHaveBeenCalled();
    await app.loadServers();
    await app.loadSites();
    backend.mcpServers.mockResolvedValue([serverStatus()]);
    await app.reload();
    await vi.advanceTimersByTimeAsync(0);
    expect(app.servers).toHaveLength(1);
    expect(backend.sitesOverview).toHaveBeenCalledTimes(2);
    engineSays(backend, { event: 'servers_changed' });
    engineSays(backend, { event: 'chats_changed' });
    expect(backend.mcpServers).toHaveBeenCalledTimes(3);
    expect(backend.sitesOverview).toHaveBeenCalledTimes(3);
  });

  it('says when a reload after missed news or a restart fails', async () => {
    for (const event of [{ kind: 'resync' }, { kind: 'engine_state', engine: { state: 'running' } }] as UiEvent[]) {
      const { app, backend } = await started();
      backend.snapshot.mockRejectedValueOnce(refused('The engine did not answer.'));
      backend.emit(event);
      await vi.advanceTimersByTimeAsync(0);
      expect(app.loadError).toBe('The engine did not answer.');
    }
  });
});

describe('events', () => {
  it('open the section they name, but never over the question about closing', async () => {
    for (const [kind, screen] of [
      ['show_approvals', 'approvals'],
      ['show_processes', 'processes'],
      ['show_schedules', 'schedules'],
    ] as const) {
      const { app, backend } = await started();
      backend.emit({ kind });
      expect(app.screen).toBe(screen);
      app.screen = 'status';
      backend.emit({ kind: 'close_requested' });
      backend.emit({ kind });
      expect(app.screen).toBe('status');
      expect(app.closeAsked).toBe(true);
    }
  });

  it('read again what each engine event makes stale', async () => {
    const { app, backend } = await started();
    const reads = (): number[] => [backend.status, backend.chatAccess, backend.history, backend.toolServer].map((f) => f.mock.calls.length);
    const after = async (event: EngineEvent): Promise<number[]> => {
      const was = reads();
      engineSays(backend, event);
      await later();
      return reads().map((n, i) => n - (was[i] ?? 0));
    };
    expect(await after({ event: 'listening', port: 1 })).toEqual([1, 1, 0, 0]);
    expect(await after({ event: 'programs_changed' })).toEqual([0, 1, 0, 1]);
    expect(await after({ event: 'undo_report', task: 't1', restored: 1, failed: [] })).toEqual([0, 0, 1, 0]);
    // A task's news also says when a connected program was last used.
    app.toolServer = toolServerView({ programs: [{ id: 'p' } as never] });
    expect((await after({ event: 'task', task: 't1', tab: 1, state: 'running', goal: 'g' }))[3]).toBe(1);
  });

  it('take the recovery report, and keep a mode change before the status is known', async () => {
    const { app, backend } = await started(snapshot({ status: null, engine: { state: 'starting' } }));
    app.recoveryDismissed = true;
    const report = { steps: [{}] } as never;
    engineSays(backend, { event: 'recovered', report });
    expect(app.recovery).toEqual(report);
    expect(app.recoveryDismissed).toBe(false);
    engineSays(backend, { event: 'mode_changed', mode: 'auto', previous: 'manual', by: 'extension' });
    expect(app.mode).toBeNull();
    expect(app.modeNote).toContain('The browser extension changed the approval mode');
  });

  it('change only the process they are about', async () => {
    const { app, backend } = await started(snapshot({ processes: [proc({ id: 'a' }), proc({ id: 'b' })] }));
    engineSays(backend, { event: 'process_changed', info: proc({ id: 'b', state: 'exited', running: false }) });
    expect(app.processes.map((p) => [p.id, p.running])).toEqual([
      ['a', true],
      ['b', false],
    ]);
  });

  it('do not read the unattended work again before any screen asked for it', async () => {
    const { app, backend } = await started();
    engineSays(backend, { event: 'unattended_changed' });
    expect(backend.unattended).not.toHaveBeenCalled();
    await app.loadUnattended();
    engineSays(backend, { event: 'unattended_changed' });
    expect(backend.unattended).toHaveBeenCalledTimes(2);
  });

  it('say why a part could not be read, but not that the engine is down', async () => {
    const { app, backend } = await started();
    backend.status.mockRejectedValueOnce({ code: 'engine_down', message: 'The engine is not running.' });
    app.invalidate('status');
    await app.flush();
    expect(app.notices).toEqual([]);
    backend.status.mockRejectedValueOnce(refused('The status could not be read.'));
    app.invalidate('status');
    await app.flush();
    expect(app.notices.map((n) => n.text)).toEqual(['The status could not be read.']);
  });

  it('forget the note of a changed call once that call no longer waits', async () => {
    const p = preview();
    const other = preview({ call_id: 'c2' });
    const { app, backend } = await started(snapshot({ approvals: [approval('t1', [p, other])] }));
    backend.decide.mockRejectedValueOnce({ code: 'changed', message: 'This request changed.' });
    backend.approvals.mockResolvedValue([approval('t1', [preview({ summary: 'new' }), preview({ call_id: 'c2', summary: 'new too' })])]);
    await app.decide('t1', [p, other], true, 'once');
    expect([app.changedNote('t1', 'c1'), app.changedNote('t1', 'c2')]).toEqual(['This request changed.', 'This request changed.']);
    backend.approvals.mockResolvedValue([approval('t1', [preview({ summary: 'new' })])]);
    app.invalidate('approvals');
    await app.flush();
    expect(app.changedNote('t1', 'c1')).toBe('This request changed.');
    expect(app.changedNote('t1', 'c2')).toBeNull();
  });

  it('says above the list when only part of what was answered is still there', async () => {
    const calls = [preview(), preview({ call_id: 'c2' })];
    const { app, backend } = await started(snapshot({ approvals: [approval('t1', calls)] }));
    backend.decide.mockRejectedValueOnce({ code: 'changed', message: 'This request changed.' });
    backend.approvals.mockResolvedValue([approval('t1', [preview({ summary: 'new' })])]);
    await app.decide('t1', calls, true, 'once');
    expect(app.changedNote('t1', 'c1')).toBe('This request changed.');
    expect(app.withdrawn).toBe('This request changed.');
  });
});

describe('actions', () => {
  it("shows the engine's refusal in the window's language", async () => {
    setLanguage('de', { 'That task has ended.': 'Diese Aufgabe ist beendet.' }, ['That task has ended.']);
    const { app, backend } = await started();
    backend.stopTask.mockRejectedValueOnce(refused('That task has ended.'));
    const r = await app.stopTask('t1');
    expect(messageOf(r)).toBe('Diese Aufgabe ist beendet.');
    if (!r.ok) expect(r.error.code).toBe('refused');
  });

  it('stops a task and reads what that changed', async () => {
    const { app, backend } = await started();
    backend.history.mockClear();
    expect((await app.stopTask('t1')).ok).toBe(true);
    expect(backend.stopTask).toHaveBeenCalledWith('t1');
    expect(backend.history).toHaveBeenCalledTimes(1);
  });

  it('keeps the answer it had when nothing was decided', async () => {
    const { app } = await started();
    await app.decide('t1', [], true, 'once');
    expect(app.answered).toBeNull();
  });

  it('removes a folder for a caller that wants no report', async () => {
    const { app, backend } = await started(snapshot({ scopes: [scope()] }));
    expect((await app.removeFolder('C:/Users/me/Downloads')).ok).toBe(true);
    expect(backend.removeFolder).toHaveBeenCalledWith('C:/Users/me/Downloads');
  });

  it('asks the app to look for and install updates, and to quit', async () => {
    const { app, backend } = await started();
    expect((await app.lookForUpdate()).ok).toBe(true);
    expect(backend.lookForUpdate).toHaveBeenCalledTimes(1);
    expect((await app.quit()).ok).toBe(true);
    // Not confirmed: the app asks first when processes run.
    expect(backend.quitApp).toHaveBeenCalledWith();
  });

  it('shows a failed start as failed still, and loads nothing', async () => {
    const failed = { state: 'failed', kind: 'ports', message: 'm', detail: 'd' } as const;
    const { app, backend } = await started(snapshot({ engine: failed, status: null }));
    backend.retryStart.mockResolvedValueOnce(failed);
    backend.snapshot.mockClear();
    await app.retryStart();
    expect(app.engine.state).toBe('failed');
    expect(backend.snapshot).not.toHaveBeenCalled();
  });

  it('keeps the close question open while its answer is on the way', async () => {
    const { app, backend } = await started();
    backend.emit({ kind: 'close_requested' });
    const slow = held<undefined>();
    backend.answerClose.mockReturnValueOnce(slow.promise);
    const answering = app.answerClose('hide', false);
    app.cancelClose();
    expect(app.closeAsked).toBe(true);
    slow.give(undefined);
    await answering;
    expect(app.closeAsked).toBe(false);
  });

  it('keeps the question about quitting open while the answer is on the way', async () => {
    const { app, backend } = await started();
    backend.emit({ kind: 'quit_requested' });
    const slow = held<undefined>();
    backend.quitApp.mockReturnValueOnce(slow.promise);
    const quitting = app.confirmQuit();
    app.cancelQuit();
    expect(app.quitAsked).toBe(true);
    slow.give(undefined);
    await quitting;
    expect(app.quitAsked).toBe(false);
    expect(backend.quitApp).toHaveBeenCalledWith(true);
  });

  it('loads the window again in the language chosen, and only when it was saved', async () => {
    const reload = vi.fn();
    vi.stubGlobal('location', { reload });
    const { app, backend } = await started();
    expect((await app.setLanguage('de')).ok).toBe(true);
    expect(reload).toHaveBeenCalledTimes(1);
    expect(app.language).toBe('de');
    backend.setLanguage.mockRejectedValueOnce(refused());
    expect((await app.setLanguage('fr')).ok).toBe(false);
    expect(reload).toHaveBeenCalledTimes(1);
    expect(app.language).toBe('de');
  });

  it('changes only the folder whose commands were switched', async () => {
    const { app } = await started(snapshot({ scopes: [scope({ path: 'C:/a' }), scope({ path: 'C:/b' })] }));
    await app.setCommands('C:/b', true);
    expect(app.scopes.map((s) => [s.path, s.commands])).toEqual([
      ['C:/a', false],
      ['C:/b', true],
    ]);
  });

  it('says which settings cannot change while the engine does not run, and sends nothing', async () => {
    const backend = fakeBackend(snapshot({ engine: { state: 'starting' } }));
    const app = new AppState(backend);
    for (const [change, sends] of [
      [() => app.setProcessSettings({ max_wait_secs: 1 }), backend.setProcessSettings],
      [() => app.setAttachmentSettings({ long_results_as_file: true }), backend.setAttachmentSettings],
      [() => app.setWorkstyleSettings({ project_instructions: false }), backend.setWorkstyleSettings],
      [() => app.setSkillOn('notes', false), backend.setWorkstyleSettings],
      [() => app.setWebSettings({ enabled: false }), backend.setWebSettings],
      [() => app.setSafetySettings({ mask_secrets: false }), backend.setSafetySettings],
      [() => app.setExtraTools({ screen: true }), backend.setExtraTools],
      [() => app.setControlSettings({ enabled: true }), backend.setControlSettings],
    ] as const) {
      const r = await change();
      expect(messageOf(r)).toContain('while Galamay runs');
      expect(sends).not.toHaveBeenCalled();
    }
  });

  it('changes the status only where there is one, before the engine runs', async () => {
    const backend = fakeBackend();
    const app = new AppState(backend);
    expect(app.mode).toBeNull();
    for (const act of [() => app.startPairing(), () => app.cancelPairing(), () => app.unlockPairing(), () => app.renamePairing('Mine'), () => app.setMode('auto')]) {
      expect((await act()).ok).toBe(true);
    }
    app.pairingLockEnded();
    app.pairingExpired();
    expect(app.status).toBeNull();
    expect(app.pairingClosed).toBeNull();
  });

  it('leaves the notice about Bypass while Bypass is what is set', async () => {
    const { app } = await started(snapshot({ bypass_ended: true }));
    await app.setMode('bypass');
    expect(app.bypassEnded).toBe(true);
    await app.setMode('manual');
    expect(app.bypassEnded).toBe(false);
  });

  it('gives back the failure of an action that returns something', async () => {
    const { app, backend } = await started();
    backend.clearProcessLogs.mockRejectedValueOnce(refused('The logs are in use.'));
    expect(messageOf(await app.clearProcessLogs())).toBe('The logs are in use.');
    backend.toolServerToken.mockRejectedValueOnce(refused('No token.'));
    expect(messageOf(await app.toolServerToken())).toBe('No token.');
    backend.signOutServer.mockRejectedValueOnce(refused('Still signing in.'));
    expect(messageOf(await app.signOutServer('notes'))).toBe('Still signing in.');
    backend.signOutServer.mockResolvedValueOnce('The service could not be told.');
    expect(await app.signOutServer('notes')).toEqual({ ok: true, note: 'The service could not be told.' });
    backend.userInstructions.mockRejectedValueOnce(refused('The file is locked.'));
    expect(messageOf(await app.readUserInstructions())).toBe('The file is locked.');
    backend.prepareSignIn.mockRejectedValueOnce(refused('No address.'));
    expect(messageOf(await app.prepareSignIn('notes'))).toBe('No address.');
    // An answer with nothing in it is no plan to show the user.
    backend.prepareSignIn.mockResolvedValueOnce(undefined as never);
    expect(messageOf(await app.prepareSignIn('notes'))).toBe('The sign-in could not be prepared.');
  });

  it('keeps what was read of a list when reading it again fails', async () => {
    const { app, backend } = await started();
    await app.loadRoles();
    await app.loadUnattended();
    backend.roles.mockRejectedValueOnce(refused('No roles.'));
    backend.unattended.mockRejectedValueOnce(refused('No work.'));
    await app.loadRoles();
    await app.loadUnattended();
    expect([app.roles, app.rolesError]).toEqual([[], 'No roles.']);
    expect(app.unattended).not.toBeNull();
    expect(app.unattendedError).toBe('No work.');
  });

  it('keeps one rule for a command allowed twice', async () => {
    const { app } = await started();
    await app.allowAlways('t1', preview(), false);
    await app.allowAlways('t1', preview(), true);
    expect(app.commandRules.map((r) => r.scope)).toEqual(['any']);
  });
});
