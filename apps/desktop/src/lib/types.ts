// What the Rust side sends, mirrored from src-tauri/src/model.rs and the
// engine's own types (galamay-engine, galamay-node, galamay-protocol wire).
// Every string in here may come from an AI's output or from a file name:
// render it as text only.

export type Access = 'read' | 'read_write';
export type Remember = 'once' | 'task';
export type Risk = 'write' | 'delete' | 'overwrite';
export type TaskState = 'running' | 'waiting_approval' | 'paused' | 'done' | 'stopped' | 'failed';
export type HistoryState = TaskState | 'unknown';
export type StepStatus = 'pending' | 'done' | 'failed' | 'undoing' | 'undone';
export type EffectOp =
  | 'list'
  | 'stat'
  | 'read'
  | 'mkdir'
  | 'write'
  | 'overwrite'
  | 'copy'
  | 'move'
  | 'delete';

export interface Effect {
  op: EffectOp;
  path?: string;
  from?: string;
  to?: string;
}

export interface CallPreview {
  call_id: string;
  tool: string;
  summary: string;
  risk: Risk;
  reversible: boolean;
  reason: string;
  effects: Effect[];
  /** The token of this exact preview; a decision names it (section 3). */
  preview: string;
  /** What a folder holds, for a call that deletes or moves one. */
  contents?: FolderContents;
}

/** What a folder holds, for a call that deletes or moves it. */
export interface FolderContents {
  /** Files below the folder, at any depth. */
  files: number;
  /** Folders below the folder, not counting the folder. */
  folders: number;
  /** Total size of the files, in bytes. */
  bytes: number;
  /** Up to 20 paths relative to the folder, `/` between names, folders
   * ending in `/`, hidden characters already escaped by the engine. */
  sample: string[];
  /** Entries counted but not in `sample`. */
  more: number;
  /** False when the count stopped early: the numbers are lower bounds. */
  complete: boolean;
}

export interface PendingApproval {
  task: string;
  tab: number;
  calls: CallPreview[];
}

export type FailureKind = 'ports' | 'in_use' | 'data_folder' | 'journal' | 'other';

export type EngineView =
  | { state: 'starting' }
  | { state: 'running' }
  | { state: 'stopped' }
  | { state: 'failed'; kind: FailureKind; message: string; detail: string };

export interface PairingView {
  code: string;
  expires_in_ms: number;
  lifetime_ms: number;
}

/** The engine's approval mode (protocol section 7, "Approval modes"). */
export type ApprovalMode = 'manual' | 'accept_edits' | 'auto' | 'bypass';

export interface StatusView {
  port: number;
  connected: boolean;
  ext_version: string | null;
  paired_origin: string | null;
  pairing: PairingView | null;
  open_tasks: number;
  mode: ApprovalMode;
}

/** What removing a folder grant changes, or changed (protocol section 7 item 2). */
export interface ScopeRemoval {
  /** One entry per grant the path names; empty when it names none. Only counted here. */
  changes: unknown[];
  /** The same in plain words, paths shortened. */
  message: string;
}

export interface ScopeView {
  path: string;
  access: Access;
  added_at: number;
  exists: boolean;
}

export interface HistoryRow {
  task: string;
  goal: string | null;
  state: HistoryState;
  reason: string | null;
  started_at: number;
  live: boolean;
  steps: number;
  done: number;
  undone: number;
  tainted: boolean;
  recovered: boolean;
}

/**
 * A card of a call, as the side panel shows it (protocol section 3). Only
 * what the window uses is listed.
 */
export interface Card {
  /** `<task>:<step>:<call id>`. */
  id: string;
  call_id: string;
  summary: string;
  /**
   * The paths of the call's effects as its approval preview shows them,
   * `from` before `to`; absent until the call is planned.
   */
  paths?: string[] | null;
}

/** Who let a change run, as the journal records it; absent for older rows. */
export type AllowedBy =
  | { by: 'user' }
  | { by: 'user_for_task' }
  | { by: 'remembered' }
  | { by: 'mode'; mode: string };

export interface JournalEntry {
  step: number;
  call_id: string;
  tool: string;
  status: StepStatus;
  summary: string;
  paths: string[];
  note: string | null;
  created_at: number;
  updated_at: number;
  allowed_by?: AllowedBy | null;
}

export interface UndoFailure {
  step: number;
  path: string;
  reason: string;
}

export interface UndoReport {
  task: string;
  restored: number;
  failed: UndoFailure[];
}

export interface UndoOutcome {
  report: UndoReport;
  journal: JournalEntry[];
}

export interface RecoveredStep {
  task: string;
  step: number;
  tool: string;
  summary: string;
  status: StepStatus;
  note: string;
}

export interface RecoveryReport {
  steps: RecoveredStep[];
}

export interface Snapshot {
  engine: EngineView;
  data_dir: string;
  app_version: string;
  status: StatusView | null;
  scopes: ScopeView[];
  approvals: PendingApproval[];
  history: HistoryRow[];
  recovery: RecoveryReport;
  warnings: string[];
  close_window: CloseWindow;
  start_at_login: boolean;
  start_in_tray: boolean;
  notify_when_hidden: boolean;
  /** Bypass was on when Galamay last quit; the mode is back to Manual. */
  bypass_ended: boolean;
  path_style: PathStyle;
}

/** What closing the window does while the engine runs: ask, hide it in the tray, or quit. */
export type CloseWindow = 'ask' | 'tray' | 'quit';

/** How paths are written on this system. */
export type PathStyle = 'windows' | 'posix';

export interface DecideInput {
  task: string;
  calls: CallPreview[];
  allow: boolean;
  remember: Remember;
}

/**
 * Why a pairing code ended. The engine may add causes later; one the app
 * does not know is shown with the engine's own reason.
 */
export type PairingClosedCause = 'paired' | 'unfinished' | 'attempts' | 'expired' | 'replaced' | 'cancelled' | 'error' | (string & {});

/** How a pairing code ended, as the engine reported it. */
export interface PairingClosed {
  cause: PairingClosedCause;
  /** The engine's own words. */
  reason: string;
}

/** An engine event, as the engine serializes it (tagged by `event`). */
export type EngineEvent =
  | { event: 'listening'; port: number }
  | { event: 'recovered'; report: RecoveryReport }
  | { event: 'connection'; connected: boolean; ext_version?: string }
  | { event: 'pairing_opened'; expires_in_secs: number }
  | { event: 'pairing_closed'; reason: string; cause: PairingClosedCause }
  | { event: 'paired'; origin: string }
  | { event: 'unpaired' }
  | { event: 'task'; task: string; tab: number; state: TaskState; reason?: string; goal: string }
  | { event: 'cards'; task: string; tab: number; cards: Card[] }
  | { event: 'approval_pending'; task: string; tab: number; calls: CallPreview[] }
  | { event: 'approval_closed'; task: string }
  | { event: 'undo_report'; task: string; restored: number; failed: UndoFailure[] }
  | { event: 'reply_ignored'; tab: number; turn: number; reason: string }
  | { event: 'reply_too_large'; tab: number; turn: number; chars: number; limit: number }
  | { event: 'mode_changed'; mode: ApprovalMode; previous: ApprovalMode; by: 'app' | 'extension' }
  | { event: 'warning'; message: string };

export type UiEvent =
  | { kind: 'engine'; event: EngineEvent }
  | { kind: 'resync' }
  | { kind: 'engine_state'; engine: EngineView }
  | { kind: 'close_requested' }
  | { kind: 'show_approvals' };

export type ErrorCode = 'invalid' | 'engine_down' | 'changed' | 'busy' | 'refused' | 'failed';
