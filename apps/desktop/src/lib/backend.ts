// The window's only way to reach the app: the Tauri commands declared in
// src-tauri/src/commands.rs. The interface lets the unit tests stand in for
// the app.

import { Channel, invoke } from '@tauri-apps/api/core';
import type {
  ApprovalMode,
  ScopeRemoval,
  Access,
  CloseWindow,
  DecideInput,
  EngineView,
  ErrorCode,
  HistoryRow,
  JournalEntry,
  PairingView,
  PendingApproval,
  ScopeView,
  Snapshot,
  StatusView,
  UiEvent,
  UndoOutcome,
} from './types.ts';

export interface Backend {
  subscribe(handler: (e: UiEvent) => void): Promise<void>;
  snapshot(): Promise<Snapshot>;
  status(): Promise<StatusView>;
  scopes(): Promise<ScopeView[]>;
  approvals(): Promise<PendingApproval[]>;
  history(): Promise<HistoryRow[]>;
  journal(task: string): Promise<JournalEntry[]>;
  startPairing(): Promise<PairingView>;
  cancelPairing(): Promise<boolean>;
  unpair(): Promise<boolean>;
  pickFolder(): Promise<string | null>;
  addFolder(path: string, access: Access): Promise<ScopeView>;
  setFolderAccess(path: string, access: Access): Promise<ScopeView>;
  removeFolder(path: string): Promise<ScopeRemoval>;
  /** What removing a folder would change; changes nothing. */
  folderRemoval(path: string): Promise<ScopeRemoval>;
  /** How many waiting calls a raise to this mode would let run. */
  modeWouldRun(mode: ApprovalMode): Promise<number>;
  decide(input: DecideInput): Promise<void>;
  undo(task: string, step: number | null): Promise<UndoOutcome>;
  stopTask(task: string): Promise<void>;
  retryStart(): Promise<EngineView>;
  answerClose(choice: 'hide' | 'quit', remember: boolean): Promise<void>;
  setCloseWindow(value: CloseWindow): Promise<void>;
  setStartAtLogin(on: boolean): Promise<boolean>;
  setStartInTray(value: boolean): Promise<void>;
  setNotifyWhenHidden(value: boolean): Promise<void>;
  /** Sets the approval mode; returns the mode in force. */
  setMode(mode: ApprovalMode): Promise<ApprovalMode>;
  /** The notice that Bypass ended with the last run was seen. */
  dismissBypassEnded(): Promise<void>;
  quitApp(): Promise<void>;
}

const CODES: readonly ErrorCode[] = ['invalid', 'engine_down', 'changed', 'busy', 'refused', 'failed'];

/** A command that did not work, with a message for the user. */
export class AppFailure extends Error {
  readonly code: ErrorCode;

  constructor(code: ErrorCode, message: string) {
    super(message);
    this.code = code;
    this.name = 'AppFailure';
  }

  /** Turns whatever a command rejected with into an AppFailure. */
  static from(e: unknown): AppFailure {
    if (e instanceof AppFailure) return e;
    if (typeof e === 'object' && e !== null) {
      const o = e as Record<string, unknown>;
      const code = o['code'];
      const message = o['message'];
      if (typeof code === 'string' && typeof message === 'string' && (CODES as string[]).includes(code)) {
        return new AppFailure(code as ErrorCode, message);
      }
    }
    return new AppFailure(
      'failed',
      'Something went wrong inside Galamay. Try again; if it keeps happening, quit Galamay from the tray and start it again.',
    );
  }
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw AppFailure.from(e);
  }
}

export const tauriBackend: Backend = {
  async subscribe(handler) {
    const channel = new Channel<UiEvent>();
    channel.onmessage = handler;
    await call<null>('subscribe', { on_event: channel });
  },
  snapshot: () => call('snapshot'),
  status: () => call('status'),
  scopes: () => call('scopes'),
  approvals: () => call('approvals'),
  history: () => call('history'),
  journal: (task) => call('journal', { task }),
  startPairing: () => call('start_pairing'),
  cancelPairing: () => call('cancel_pairing'),
  unpair: () => call('unpair'),
  pickFolder: () => call('pick_folder'),
  addFolder: (path, access) => call('add_folder', { path, access }),
  setFolderAccess: (path, access) => call('set_folder_access', { path, access }),
  removeFolder: (path) => call('remove_folder', { path }),
  folderRemoval: (path) => call('folder_removal', { path }),
  modeWouldRun: (mode) => call('mode_would_run', { mode }),
  decide: (input) => call('decide', { input }),
  undo: (task, step) => call('undo', { task, step }),
  stopTask: (task) => call('stop_task', { task }),
  retryStart: () => call('retry_start'),
  answerClose: (choice, remember) => call('answer_close', { choice, remember }),
  setCloseWindow: (value) => call('set_close_window', { value }),
  setStartAtLogin: (on) => call('set_start_at_login', { on }),
  setStartInTray: (value) => call('set_start_in_tray', { value }),
  setNotifyWhenHidden: (value) => call('set_notify_when_hidden', { value }),
  setMode: (mode) => call('set_mode', { mode }),
  dismissBypassEnded: () => call('dismiss_bypass_ended'),
  quitApp: () => call('quit_app'),
};
