// The window's state. It is loaded once with a snapshot and then kept
// current by the app's events: each event marks the parts it affects as
// stale, and those parts are fetched again together a moment later. A
// response that arrives after a newer request for the same part is dropped,
// so the screen never goes back to an older state.

import { SvelteSet } from 'svelte/reactivity';
import { say, tr, trn } from '../generated/i18n/tr.ts';
import { AppFailure, type Backend } from './backend.ts';
import { fingerprint } from './approval.ts';
import { nativePathsIn, replyTooLargeText, setPathStyle } from './text.ts';
import { modeInfo } from './modes.ts';
import { DEFAULT_LOOK, applyLook } from './look.ts';
import type {
  AccessLevel,
  ToolGroup,
  CheckLine,
  ChatAccess,
  PendingPlan,
  SiteSize,
  ChatView,
  ApprovalMode,
  Access,
  CallPreview,
  CloseWindow,
  CommandRule,
  EngineEvent,
  EngineView,
  HistoryRow,
  Look,
  UpdateView,
  WindowAction,
  Card,
  JournalEntry,
  PairingClosed,
  PendingApproval,
  ProcessInfo,
  ProcessSettings,
  AttachmentSettings,
  ControlSettings,
  ControlStatus,
  ToolServerView,
  McpConfig,
  ProbeReport,
  SitesView,
  RuleDraft,
  SafetySettings,
  WebSettings,
  ExtraTools,
  WindowChoice,
  ServerStatus,
  SignInPlan,
  RecoveryReport,
  Remember,
  ScopeView,
  Snapshot,
  StatusView,
  TodoList,
  ChatInstructions,
  Role, SavedCommand, SavedHook, SavedPrompt, ScheduleDraft, Unattended,
  SkillInfo,
  WorkStyleSettings,
  WatchInfo,
  UiEvent,
  UndoReport,
  FirstSetup,
} from './types.ts';

export type Screen =
  | 'status'
  | 'pairing'
  | 'folders'
  | 'approvals'
  | 'history'
  | 'processes'
  | 'servers'
  | 'skills'
  | 'schedules'
  | 'settings'
  | 'general'
  | 'privacy'
  | 'developers'
  | 'about'
  | 'help';
type Slice = 'status' | 'scopes' | 'approvals' | 'history' | 'processes' | 'todos' | 'uses' | 'access' | 'watches' | 'tools';

export interface Notice {
  id: number;
  text: string;
}

/** How long changes are gathered before the affected parts are fetched. */
export const REFRESH_DELAY_MS = 40;
/** Most notices kept. */
export const MAX_NOTICES = 20;
/** Most cards whose paths are kept. */
export const MAX_CARD_PATHS_KEPT = 2000;

export type Result = { ok: true } | { ok: false; error: AppFailure };

/** A failure as it is shown: most messages are sentences the engine wrote, said in the user's language. */
function spoken(e: unknown): AppFailure {
  const f = AppFailure.from(e);
  const message = say(f.message);
  return message === f.message ? f : new AppFailure(f.code, message);
}

export class AppState {
  readonly backend: Backend;
  /** The first snapshot has arrived. */
  ready = $state(false);
  /** The first snapshot could not be loaded. */
  loadError = $state<string | null>(null);
  engine = $state<EngineView>({ state: 'starting' });
  dataDir = $state('');
  appVersion = $state('');
  status = $state<StatusView | null>(null);
  /** When the pairing code on screen was received (performance.now()). */
  pairingAt = $state(0);
  /** When the status that shows the pairing lock was read, for its countdown. */
  lockAt = $state(0);
  scopes = $state<ScopeView[]>([]);
  approvals = $state<PendingApproval[]>([]);
  history = $state<HistoryRow[]>([]);
  /** The AI's processes: this run's, running first, then earlier runs'. */
  processes = $state<ProcessInfo[]>([]);
  /** The AI's task list of each chat, the one written last first. */
  todoLists = $state<TodoList[]>([]);
  /** What each chat was given at its start from instruction files and skills, the newest chat first. */
  instructionUses = $state<ChatInstructions[]>([]);
  /** The settings for instruction files and skills, while the engine runs. */
  workstyleSettings = $state<WorkStyleSettings | null>(null);
  /** The skill folders found; null until the Skills screen first loads them. */
  skills = $state<SkillInfo[] | null>(null);
  skillsError = $state<string | null>(null);
  /** The user's own commands; null until the Skills screen first loads them. */
  myCommands = $state<SavedCommand[] | null>(null);
  myCommandsError = $state<string | null>(null);
  /** The user's hooks; null until the Skills screen first loads them. */
  hooks = $state<SavedHook[] | null>(null);
  hooksError = $state<string | null>(null);
  /** The file of a list of hooks that could not be read. */
  hooksLost = $state<string | null>(null);
  /** The user's roles; null until a screen first loads them. */
  roles = $state<Role[] | null>(null);
  rolesError = $state<string | null>(null);
  /** The user's saved prompts; null until the Skills screen first loads them. */
  prompts = $state<SavedPrompt[] | null>(null);
  promptsError = $state<string | null>(null);
  /** The scheduled messages and process updates; null until a page first loads them. */
  unattended = $state<Unattended | null>(null);
  unattendedError = $state<string | null>(null);
  /** The AI's running watches on files and folders, the newest first. */
  watches = $state<WatchInfo[]>([]);
  /** The process settings, while the engine runs. */
  processSettings = $state<ProcessSettings | null>(null);
  /** Output lines so far, by process id, from the engine's output events. */
  outputLines = $state<Record<string, number>>({});
  /** The attachment settings, while the engine runs. */
  attachmentSettings = $state<AttachmentSettings | null>(null);
  /** Whether values that look like secrets are masked, while the engine runs. */
  safetySettings = $state<SafetySettings | null>(null);
  /** The rules of the Auto allow-list, while the engine runs. */
  commandRules = $state<CommandRule[]>([]);
  /** What the user allows the web tools; read when the Settings screen opens. */
  webSettings = $state<WebSettings | null>(null);
  extraTools = $state<ExtraTools | null>(null);
  /** The control server's settings and, while it runs, its address and token. */
  control = $state<ControlStatus | null>(null);
  /** The tool server for other programs and who is connected to it. */
  toolServer = $state<ToolServerView | null>(null);
  /** The chats and what may run in each; empty until the engine runs. */
  chatAccess = $state<ChatAccess[]>([]);
  /** Plans the AI sent that wait for the user's answer. */
  pendingPlans = $state<PendingPlan[]>([]);
  /** The size of a result for each site. */
  siteSizes = $state<SiteSize[]>([]);
  /** The newest site check of each chat tab, by tab, from the snapshot and the engine's events. */
  probes = $state<Record<number, ProbeReport>>({});
  /** What the last self-check found; null until one ran. */
  selfCheck = $state.raw<CheckLine[] | null>(null);
  /** The tool servers as set, and how each is doing; null until the screen first loads them. */
  mcpConfig = $state<McpConfig | null>(null);
  servers = $state<ServerStatus[] | null>(null);
  serversError = $state<string | null>(null);
  /** Which ready-made connections' programs are on this computer, by id: a hint to sort by, never a promise. */
  programsFound = $state<Record<string, boolean>>({});
  /** The sites the extension supports and the chat tabs it reported; null until Home or the Browser page first loads them. */
  sites = $state<SitesView | null>(null);
  /** The user asked to quit while the AI's processes run, and the question is open. */
  quitAsked = $state(false);
  recovery = $state<RecoveryReport>({ steps: [] });
  recoveryDismissed = $state(false);
  notices = $state<Notice[]>([]);
  /** What closing the window does, from `desktop-prefs.json`. */
  closeWindow = $state<CloseWindow>('ask');
  /** Whether Windows starts Galamay at sign-in, as Windows has it. */
  startAtLogin = $state(false);
  /** Whether Galamay then starts in the tray. */
  startInTray = $state(false);
  /** Whether a Windows notification says, while the window is hidden, how many changes wait. */
  notifyWhenHidden = $state(true);
  /** A copy set up before 0.5 still asks, and the user has not answered the offer to change that. */
  openOffer = $state(false);
  /** What this new copy set up by itself, until the user has seen it. */
  firstSetup = $state<FirstSetup | null>(null);
  /** The folder a browser loads the extension from, and why it could not be written. */
  extensionFolder = $state<string | null>(null);
  extensionProblem = $state<string | null>(null);
  /** A folder the user dropped on the window, until Folders has taken it. */
  droppedFolder = $state<string | null>(null);
  /** The task whose details History shows; Home sets it to lead there. */
  openedTask = $state<string | null>(null);
  /** The process whose row Running shows opened; null leaves the choice to the page. */
  openedProcess = $state<string | null>(null);
  /** The task lists of ended tasks the user opened, as each task left it. */
  taskTodos = $state<Record<string, TodoList | null>>({});
  /** The last change of the approval mode made from the browser, in words. */
  modeNote = $state<string | null>(null);
  /** The user closed the window and the question about it is open. */
  closeAsked = $state(false);
  /**
   * How the last pairing code stopped working, unless the user ended it
   * here (cancelled it, or got a new one) or it paired.
   */
  pairingClosed = $state<PairingClosed | null>(null);
  /** The origin that paired while this window was open. */
  justPaired = $state<string | null>(null);
  /**
   * The paths of each call's card as its approval preview showed them, by
   * card id (`<task>:<step>:<call id>`), from the engine's card events: the
   * forms in which a step's text names its paths.
   */
  cardPaths = $state<Record<string, string[]>>({});
  /**
   * The calls running now, by task, from the engine's card events: each with
   * when it started, when Galamay stops waiting and the progress its server
   * reported. A call leaves when its card says it is no longer running.
   */
  runningCalls = $state<Record<string, Card[]>>({});
  /** Journals of the tasks the user opened. */
  journals = $state<Record<string, JournalEntry[]>>({});
  journalErrors = $state<Record<string, string>>({});
  /** The last undo of each task. */
  undoReports = $state<Record<string, UndoReport>>({});
  /** A request the user was looking at stopped waiting without an answer from here. */
  withdrawn = $state<string | null>(null);
  /**
   * Calls the user answered while the request on screen was out of date:
   * by task and call id, the message to show on the new request.
   */
  changed = $state<Record<string, string>>({});
  screen = $state<Screen>('status');
  /** Where an update of Galamay stands. */
  update = $state<UpdateView>({ state: 'not_set_up' });
  /** Whether Galamay looks for updates by itself. */
  lookForUpdates = $state(true);
  /** The language chosen for the window; null follows the system's. */
  language = $state<string | null>('en');
  /** How the window looks. */
  look = $state<Look>(DEFAULT_LOOK);
  /** The last answer given in this window: the arm takes it to History. */
  answered = $state<{ calls: string[]; allow: boolean; text: string } | null>(null);
  /** Actions in flight, such as `unpair` or `undo:<task>`. */
  readonly busy = new SvelteSet<string>();

  private gen: Record<Slice, number> = {
    status: 0,
    scopes: 0,
    approvals: 0,
    history: 0,
    processes: 0,
    todos: 0,
    uses: 0,
    access: 0,
    watches: 0, tools: 0,
  };
  // Bookkeeping below is never rendered, so it need not be reactive.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  private journalGen = new Map<string, number>();
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  private stale = new Set<Slice>();
  // The calls whose card events, and the tasks whose end, came since the last reload began.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  private callsSinceReload = new Set<string>();
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  private endedSinceReload = new Set<string>();
  private staleJournals = false;
  private timer: ReturnType<typeof setTimeout> | null = null;
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  private openTasks = new Set<string>();
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  private decidedHere = new Set<string>();
  private cancelledHere = false;
  private replacedHere = false;
  private noticeId = 0;

  constructor(backend: Backend) {
    this.backend = backend;
  }

  /** The paths of a step's card, as its approval preview showed them. */
  stepPaths(task: string, step: number, callId: string): string[] {
    return this.cardPaths[`${task}:${String(step)}:${callId}`] ?? [];
  }

  private keepCardPaths(cards: readonly Card[]): void {
    const fresh = cards.flatMap((c): [string, string[]][] => (c.paths && c.paths.length > 0 ? [[c.id, [...c.paths]]] : []));
    if (fresh.length === 0) return;
    const ids = fresh.map(([id]) => id);
    // Only the newest cards are kept, so a long session cannot grow this
    // without end; a card that changed counts as new.
    const kept = Object.entries(this.cardPaths).filter(([id]) => !ids.includes(id));
    this.cardPaths = Object.fromEntries([...kept, ...fresh].slice(-MAX_CARD_PATHS_KEPT));
  }

  private keepRunning(task: string, cards: readonly Card[]): void {
    const changed = cards.filter((c) => c.status !== undefined);
    if (changed.length === 0) return;
    const ids = changed.map((c) => c.id);
    for (const id of ids) this.callsSinceReload.add(id);
    const next = [...(this.runningCalls[task] ?? []).filter((c) => !ids.includes(c.id)), ...changed.filter((c) => c.status === 'running')];
    this.setRunning(task, next);
  }

  private setRunning(task: string, calls: Card[]): void {
    const rest = Object.entries(this.runningCalls).filter(([t]) => t !== task);
    this.runningCalls = Object.fromEntries(calls.length > 0 ? [...rest, [task, calls]] : rest);
  }

  /**
   * Takes the running calls a snapshot lists. A call whose card event came
   * while the snapshot was read stays as the event left it, and so does a
   * task that ended meanwhile: the event is the newer word.
   */
  private takeRunning(listed: Record<string, Card[]>): void {
    const tasks = [...Object.keys(listed), ...Object.keys(this.runningCalls).filter((t) => !(t in listed))];
    const out: [string, Card[]][] = [];
    for (const task of tasks) {
      if (this.endedSinceReload.has(task)) continue;
      const calls = [
        ...(listed[task] ?? []).filter((c) => c.status === 'running' && !this.callsSinceReload.has(c.id)),
        ...(this.runningCalls[task] ?? []).filter((c) => this.callsSinceReload.has(c.id)),
      ];
      if (calls.length > 0) out.push([task, calls]);
    }
    this.runningCalls = Object.fromEntries(out);
  }

  /** Subscribes to events first, then loads everything. */
  async start(): Promise<void> {
    try {
      await this.backend.subscribe((e) => {
        this.onEvent(e);
      });
      await this.reload();
      void this.loadUpdate();
    } catch (e) {
      this.loadError = spoken(e).message;
    }
  }

  /** Loads everything again. */
  async reload(): Promise<void> {
    const g = this.bump(['status', 'scopes', 'approvals', 'history', 'processes', 'todos', 'uses', 'access', 'watches', 'tools']);
    this.callsSinceReload.clear();
    this.endedSinceReload.clear();
    const s = await this.backend.snapshot();
    this.applySnapshot(s, g);
    // An app built before running calls were listed sends none: what the events gave stays.
    if (s.running_calls) this.takeRunning(s.running_calls);
    this.ready = true;
    this.loadError = null;
    await this.refreshJournals();
  }

  private bump(slices: Slice[]): Record<Slice, number> {
    const out = {} as Record<Slice, number>;
    for (const s of slices) {
      this.gen[s] += 1;
      out[s] = this.gen[s];
    }
    return out;
  }

  private applySnapshot(s: Snapshot, g: Record<Slice, number>): void {
    setPathStyle(s.path_style);
    this.engine = s.engine;
    this.dataDir = s.data_dir;
    this.appVersion = s.app_version;
    this.closeWindow = s.close_window;
    this.startAtLogin = s.start_at_login;
    this.startInTray = s.start_in_tray;
    this.notifyWhenHidden = s.notify_when_hidden;
    this.look = s.look;
    this.lookForUpdates = s.look_for_updates;
    applyLook(s.look);
    this.openOffer = s.open_offer;
    this.firstSetup = s.first_setup;
    this.extensionFolder = s.extension_folder;
    this.extensionProblem = s.extension_problem;
    this.recovery = s.recovery;
    for (const w of s.warnings) this.notice(say(w));
    if (g.status === this.gen.status) this.setStatus(s.status);
    if (g.scopes === this.gen.scopes) this.scopes = s.scopes;
    if (g.approvals === this.gen.approvals) this.setApprovals(s.approvals);
    if (g.history === this.gen.history) this.history = s.history;
    if (g.processes === this.gen.processes) this.processes = s.processes;
    if (g.todos === this.gen.todos) this.todoLists = s.todo_lists ?? [];
    if (g.uses === this.gen.uses) this.instructionUses = s.instruction_uses ?? [];
    this.workstyleSettings = s.workstyle_settings ?? null;
    if (g.access === this.gen.access) {
      this.chatAccess = s.chat_access ?? [];
      this.pendingPlans = s.pending_plans ?? [];
      this.siteSizes = s.site_sizes ?? [];
    }
    if (g.watches === this.gen.watches) this.watches = s.watches ?? [];
    this.processSettings = s.process_settings;
    this.attachmentSettings = s.attachment_settings;
    this.safetySettings = s.safety_settings;
    this.commandRules = s.command_rules ?? [];
    this.extraTools = s.extra_tools ?? null;
    this.control = s.control;
    if (g.tools === this.gen.tools) this.toolServer = s.tool_server ?? null;
    this.takeProbes(s.probes);
    if (this.servers !== null) void this.loadServers();
    void this.loadWebSettings();
    if (this.sites !== null) void this.loadSites();
    // A running engine whose status could not be read in this snapshot
    // would leave the window saying it is starting; ask for it again.
    if (s.engine.state === 'running' && s.status === null) this.invalidate('status');
  }

  /** Keeps the newer of each tab's report: an event may have come while the snapshot was read. */
  private takeProbes(listed: readonly ProbeReport[]): void {
    const fresh = listed.filter((p) => (this.probes[p.tab]?.at_ms ?? -1) < p.at_ms);
    if (fresh.length > 0) this.probes = { ...this.probes, ...Object.fromEntries(fresh.map((p) => [p.tab, p])) };
  }

  private setStatus(s: StatusView | null): void {
    const before = this.status?.pairing?.code;
    this.status = s;
    if (s?.pairing && s.pairing.code !== before) this.pairingAt = performance.now();
    if (s?.pairing_lock) this.lockAt = performance.now();
  }

  private setApprovals(next: PendingApproval[]): void {
    const keys = (list: PendingApproval[]): Set<string> =>
      // eslint-disable-next-line svelte/prefer-svelte-reactivity
      new Set(list.flatMap((p) => p.calls.map((c) => fingerprint(p.task, c))));
    const now = keys(next);
    const gone = [...keys(this.approvals)].filter((k) => !now.has(k) && !this.decidedHere.has(k));
    if (gone.length > 0 && this.screen === 'approvals') {
      this.withdrawn = trn(
        gone.length,
        'A request you had not answered here is no longer waiting. It was answered in the browser, or withdrawn because the chat moved on. Nothing was decided here.',
        '{n} requests you had not answered here are no longer waiting. They were answered in the browser, or withdrawn because the chat moved on. Nothing was decided here.',
      );
    }
    for (const k of this.decidedHere) if (!now.has(k)) this.decidedHere.delete(k);
    // eslint-disable-next-line svelte/prefer-svelte-reactivity
    const waiting = new Set(next.flatMap((p) => p.calls.map((c) => callKey(p.task, c.call_id))));
    if (Object.keys(this.changed).some((k) => !waiting.has(k))) {
      this.changed = Object.fromEntries(Object.entries(this.changed).filter(([k]) => waiting.has(k)));
    }
    this.approvals = next;
  }

  /** The "this request changed" message for a call on screen, if any. */
  changedNote(task: string, callId: string): string | null {
    return this.changed[callKey(task, callId)] ?? null;
  }

  dismissChanged(task: string, callId: string): void {
    const k = callKey(task, callId);
    if (k in this.changed) this.changed = Object.fromEntries(Object.entries(this.changed).filter(([x]) => x !== k));
  }

  /**
   * After an answer was refused because the request on screen was out of
   * date: the new version of each call, if one waits, carries the message;
   * if none does, the message shows above the list.
   */
  private markChanged(task: string, calls: CallPreview[], message: string): void {
    const group = this.approvals.find((p) => p.task === task);
    const replaced = calls.filter((c) =>
      group?.calls.some((w) => w.call_id === c.call_id && fingerprint(task, w) !== fingerprint(task, c)),
    );
    if (replaced.length > 0) {
      const next = { ...this.changed };
      for (const c of replaced) next[callKey(task, c.call_id)] = message;
      this.changed = next;
    }
    if (replaced.length < calls.length) {
      this.withdrawn =
        replaced.length > 0
          ? message
          : tr('This request is no longer waiting for your answer. It was answered in the browser, or withdrawn because the chat moved on. Nothing was decided.');
    }
  }

  notice(text: string): void {
    if (this.notices.some((n) => n.text === text)) return;
    this.noticeId += 1;
    this.notices = [...this.notices, { id: this.noticeId, text }].slice(-MAX_NOTICES);
  }

  dismissNotice(id: number): void {
    this.notices = this.notices.filter((n) => n.id !== id);
  }

  /** Handles one event from the app. */
  onEvent(e: UiEvent): void {
    switch (e.kind) {
      case 'engine_state':
        this.engine = e.engine;
        if (e.engine.state === 'running') {
          void this.reload().catch((err: unknown) => {
            this.loadError = spoken(err).message;
          });
        }
        return;
      case 'resync':
        // Card events were missed, so which calls still run is not known
        // until the snapshot lists them again.
        this.runningCalls = {};
        void this.reload().catch((err: unknown) => {
          this.loadError = spoken(err).message;
        });
        return;
      case 'close_requested':
        this.closeAsked = true;
        return;
      case 'show_approvals':
        if (!this.closeAsked) this.screen = 'approvals';
        return;
      case 'show_processes':
        if (this.closeAsked) return;
        if (e.id) this.showProcess(e.id);
        else this.screen = 'processes';
        return;
      case 'show_schedules':
        if (!this.closeAsked) this.screen = 'schedules';
        return;
      case 'show_home':
        if (!this.closeAsked) this.screen = 'status';
        return;
      case 'dropped':
        this.dropped(e.path);
        return;
      case 'update':
        this.update = e.update;
        return;
      case 'quit_requested':
        this.closeAsked = false;
        this.quitAsked = true;
        this.invalidate('processes');
        return;
      case 'engine':
        this.onEngineEvent(e.event);
        return;
    }
  }

  private onEngineEvent(e: EngineEvent): void {
    switch (e.event) {
      case 'listening':
      case 'connection':
      case 'other_browser':
      case 'pairing_opened':
      case 'pairing_locked':
      case 'pairing_unlocked':
      case 'unpaired':
        // A browser that connects or leaves opens or closes chats.
        this.invalidate('status', 'access');
        return;
      case 'access_changed':
      case 'default_access_changed':
        this.invalidate('status', 'access');
        return;
      case 'plan_submitted':
      case 'plan_closed':
        this.invalidate('access');
        return;
      case 'paired':
        this.justPaired = e.origin;
        this.pairingClosed = null;
        this.invalidate('status');
        return;
      case 'pairing_closed':
        if (e.cause === 'paired') this.pairingClosed = null;
        else if (e.cause === 'cancelled' && this.cancelledHere) this.pairingClosed = null;
        else if (e.cause === 'replaced' && this.replacedHere) this.pairingClosed = null;
        else this.pairingClosed = { cause: e.cause, reason: e.reason };
        if (e.cause === 'cancelled') this.cancelledHere = false;
        if (e.cause === 'replaced') this.replacedHere = false;
        this.invalidate('status');
        return;
      case 'activity':
        this.history = this.history.map((h) => (h.task === e.task ? { ...h, activity: e.activity } : h));
        return;
      case 'task':
        if (e.state === 'done' || e.state === 'stopped' || e.state === 'failed') {
          this.endedSinceReload.add(e.task);
          this.setRunning(e.task, []);
        }
        // The event carries the chat's label; a new title also reaches the request waiting for it.
        this.invalidate('status', 'history', 'approvals', 'todos', 'uses', 'access');
        // A connected program's call shows as its last use.
        if (this.toolServer?.programs.length) this.invalidate('tools');
        this.staleJournals = true;
        return;
      case 'cards':
        this.keepCardPaths(e.cards);
        this.keepRunning(e.task, e.cards);
        // The AI writes its task list with a call, and every call has a card.
        this.invalidate('history', 'todos', 'uses');
        this.staleJournals = true;
        return;
      case 'undo_report':
        this.invalidate('history');
        this.staleJournals = true;
        return;
      case 'approval_pending':
      case 'approval_closed':
        this.invalidate('approvals');
        return;
      case 'recovered':
        this.recovery = e.report;
        this.recoveryDismissed = false;
        return;
      case 'reply_ignored':
        this.notice(tr('A reply in a chat was not acted on: {reason}', { reason: say(e.reason) }));
        return;
      case 'reply_too_large':
        this.notice(replyTooLargeText(e.chars, e.limit));
        return;
      case 'mode_changed':
        if (this.status) this.status = { ...this.status, mode: e.mode };
        this.modeNote = e.by === 'extension' ? tr('The browser extension changed the approval mode to {label}.', { label: modeInfo(e.mode).label }) : null;
        // Calls the new mode allows were decided at once.
        this.invalidate('approvals');
        return;
      case 'warning':
        this.notice(say(e.message));
        return;
      case 'unattended_changed':
        if (this.unattended !== null) void this.loadUnattended();
        return;
      case 'unattended_notice':
        this.notice(say(e.what));
        return;
      case 'process_started':
      case 'process_changed': {
        const info = e.info;
        const at = this.processes.findIndex((p) => !p.earlier && p.id === info.id);
        this.processes = at >= 0 ? this.processes.map((p, i) => (i === at ? info : p)) : [info, ...this.processes];
        this.invalidate('processes', 'history');
        return;
      }
      case 'process_output':
        this.outputLines = { ...this.outputLines, [e.id]: e.lines };
        return;
      case 'process_notice':
        this.notice(tr('A process started by the AI: {what}', { what: say(e.what) }));
        return;
      case 'servers_changed':
        if (this.servers !== null) void this.loadServers();
        return;
      case 'programs_changed':
        this.invalidate('tools', 'access');
        return;
      case 'chats_changed':
        if (this.sites !== null) void this.loadSites();
        return;
      case 'probe_report':
        // The report is all there is to know: nothing is fetched again.
        this.takeProbes([e.report]);
        return;
    }
  }

  /** Marks parts as stale; they are fetched again shortly, together. */
  invalidate(...slices: Slice[]): void {
    for (const s of slices) this.stale.add(s);
    if (this.timer === null) {
      this.timer = setTimeout(() => {
        this.timer = null;
        void this.flush();
      }, REFRESH_DELAY_MS);
    }
  }

  /** Fetches every stale part now. */
  async flush(): Promise<void> {
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    const slices = [...this.stale];
    this.stale.clear();
    const journals = this.staleJournals;
    this.staleJournals = false;
    const g = this.bump(slices);
    const jobs: Promise<unknown>[] = [];
    const take = <T>(slice: Slice, p: Promise<T>, apply: (v: T) => void): void => {
      jobs.push(
        p.then(
          (v) => {
            if (g[slice] === this.gen[slice]) apply(v);
          },
          (err: unknown) => {
            const f = AppFailure.from(err);
            if (f.code !== 'engine_down') this.notice(say(f.message));
          },
        ),
      );
    };
    for (const s of slices) {
      switch (s) {
        case 'status':
          take(s, this.backend.status(), (v) => this.setStatus(v));
          break;
        case 'scopes':
          take(s, this.backend.scopes(), (v) => (this.scopes = v));
          break;
        case 'approvals':
          take(s, this.backend.approvals(), (v) => this.setApprovals(v));
          break;
        case 'history':
          take(s, this.backend.history(), (v) => (this.history = v));
          break;
        case 'processes':
          take(s, this.backend.processes(), (v) => (this.processes = v));
          break;
        case 'todos':
          take(s, this.backend.todoLists(), (v) => (this.todoLists = v));
          break;
        case 'uses':
          take(s, this.backend.instructionUses(), (v) => (this.instructionUses = v));
          break;
        case 'access':
          take(s, Promise.all([this.backend.chatAccess(), this.backend.pendingPlans()]), ([chats, plans]) => {
            this.chatAccess = chats;
            this.pendingPlans = plans;
          });
          break;
        case 'watches':
          take(s, this.backend.watches(), (v) => (this.watches = v));
          break;
        case 'tools':
          take(s, this.backend.toolServer(), (v) => (this.toolServer = v));
          break;
      }
    }
    if (journals) jobs.push(this.refreshJournals());
    await Promise.all(jobs);
  }

  /** Shows a task's steps and keeps them current while open. */
  async openTask(task: string): Promise<void> {
    this.openTasks.add(task);
    await this.loadJournal(task);
  }

  closeTask(task: string): void {
    this.openTasks.delete(task);
  }

  private async loadJournal(task: string): Promise<void> {
    const g = (this.journalGen.get(task) ?? 0) + 1;
    this.journalGen.set(task, g);
    try {
      const j = await this.backend.journal(task);
      if (g === this.journalGen.get(task)) {
        this.journals = { ...this.journals, [task]: j };
        if (task in this.journalErrors) {
          this.journalErrors = Object.fromEntries(Object.entries(this.journalErrors).filter(([k]) => k !== task));
        }
      }
    } catch (e) {
      this.journalErrors = { ...this.journalErrors, [task]: spoken(e).message };
    }
  }

  private async refreshJournals(): Promise<void> {
    await Promise.all([...this.openTasks].map((t) => this.loadJournal(t)));
  }

  private async guarded(key: string, f: () => Promise<void>): Promise<Result> {
    if (this.busy.has(key)) {
      return { ok: false, error: new AppFailure('busy', tr('This is already in progress.')) };
    }
    this.busy.add(key);
    try {
      await f();
      return { ok: true };
    } catch (e) {
      return { ok: false, error: spoken(e) };
    } finally {
      this.busy.delete(key);
    }
  }

  startPairing(): Promise<Result> {
    return this.guarded('pairing', async () => {
      this.pairingClosed = null;
      this.justPaired = null;
      // A code on screen is replaced by the new one; the engine says so.
      this.replacedHere = this.status?.pairing != null;
      const view = await this.backend.startPairing();
      this.gen.status += 1;
      if (this.status) {
        this.status = { ...this.status, pairing: view };
        this.pairingAt = performance.now();
      }
      this.invalidate('status');
    });
  }

  cancelPairing(): Promise<Result> {
    return this.guarded('pairing', async () => {
      this.cancelledHere = true;
      this.pairingClosed = null;
      await this.backend.cancelPairing();
      this.gen.status += 1;
      if (this.status) this.status = { ...this.status, pairing: null };
      this.invalidate('status');
    });
  }

  /** Ends the pairing lock early. Only this window can; nothing the AI or the browser sends reaches it. */
  unlockPairing(): Promise<Result> {
    return this.guarded('pairing', async () => {
      await this.backend.unlockPairing();
      this.gen.status += 1;
      if (this.status) this.status = { ...this.status, pairing_lock: null };
      this.invalidate('status');
    });
  }

  /** The lock's time ran out: drop it, and read the status again. */
  pairingLockEnded(): void {
    if (this.status?.pairing_lock) {
      this.gen.status += 1;
      this.status = { ...this.status, pairing_lock: null };
      this.invalidate('status');
    }
  }

  /**
   * The code on screen ran out: drop it. The engine says itself how the code
   * ended; it is not asked again here, because a pairing that is being
   * finished keeps its code listed for up to 10 seconds past its time
   * (protocol section 2, "Pending pairing"), and asking would bring the
   * code back only to drop it again.
   */
  pairingExpired(): void {
    if (this.status?.pairing) {
      this.gen.status += 1;
      this.status = { ...this.status, pairing: null };
      this.pairingClosed ??= { cause: 'expired', reason: tr('The pairing code expired.') };
    }
  }

  unpair(): Promise<Result> {
    return this.guarded('unpair', async () => {
      await this.backend.unpair();
      this.justPaired = null;
      this.invalidate('status');
    });
  }

  /**
   * Gives the pairing a name, or with null or a blank name takes the name
   * away. The engine keeps it with the pairing; the status is read again
   * either way, so a pairing that ended meanwhile shows as ended.
   */
  renamePairing(name: string | null): Promise<Result> {
    return this.guarded('rename-pairing', async () => {
      try {
        const now = await this.backend.renamePairing(name);
        this.gen.status += 1;
        if (this.status?.paired) this.status = { ...this.status, paired: { ...this.status.paired, name: now } };
      } finally {
        this.invalidate('status');
      }
    });
  }

  pickFolder(): Promise<{ path: string | null; error: AppFailure | null }> {
    return this.backend.pickFolder().then(
      (path) => ({ path, error: null }),
      (e: unknown) => ({ path: null, error: spoken(e) }),
    );
  }

  /** Grants a folder; `report` is the grant as the app has it. A folder that had one keeps what was chosen for it. */
  addFolder(path: string, access: Access, report: (granted: ScopeView) => void = () => undefined): Promise<Result> {
    return this.guarded('folders', async () => {
      report(await this.backend.addFolder(path, access));
      this.invalidate('scopes');
      await this.flush();
    });
  }

  setFolderAccess(path: string, access: Access, commands?: boolean): Promise<Result> {
    return this.guarded('folders', async () => {
      try {
        await this.backend.setFolderAccess(path, access, commands);
      } finally {
        this.invalidate('scopes');
        await this.flush();
      }
    });
  }

  /** What removing a folder would change, in plain words, or why that is not known. */
  async folderRemoval(path: string): Promise<{ ok: true; message: string } | { ok: false; error: AppFailure }> {
    try {
      return { ok: true, message: say((await this.backend.folderRemoval(path)).message) };
    } catch (e) {
      return { ok: false, error: spoken(e) };
    }
  }

  /** Removes a folder grant; `report` is what is true now, in plain words. */
  removeFolder(path: string, report: (message: string) => void = () => undefined): Promise<Result> {
    return this.guarded('folders', async () => {
      try {
        report(say((await this.backend.removeFolder(path)).message));
      } finally {
        this.invalidate('scopes');
        await this.flush();
      }
    });
  }

  /**
   * Answers calls exactly as they were shown: each carries the preview token
   * of the approval on screen, and the engine decides nothing if any of them
   * is out of date. Then the new request is shown with a message.
   */
  decide(task: string, calls: CallPreview[], allow: boolean, remember: Remember): Promise<Result> {
    return this.guarded(`decide:${task}`, async () => {
      const keys = calls.map((c) => fingerprint(task, c));
      for (const k of keys) this.decidedHere.add(k);
      let failure: AppFailure | null = null;
      try {
        await this.backend.decide({ task, calls, allow, remember });
        for (const c of calls) this.dismissChanged(task, c.call_id);
        const c = calls[0];
        if (c) this.answered = { calls: calls.map((x) => x.call_id), allow, text: nativePathsIn(say(c.summary), c.effects.flatMap((e) => [e.path, e.from, e.to])) };
      } catch (e) {
        failure = AppFailure.from(e);
      }
      try {
        this.invalidate('approvals', 'history');
        await this.flush();
      } finally {
        // Kept until the list is fresh, so a refused answer is not also
        // reported as "no longer waiting".
        if (failure) for (const k of keys) this.decidedHere.delete(k);
      }
      if (failure) {
        if (failure.code === 'changed') this.markChanged(task, calls, say(failure.message));
        throw failure;
      }
    });
  }

  undo(task: string, step: number | null): Promise<Result> {
    return this.guarded(`undo:${task}`, async () => {
      try {
        const out = await this.backend.undo(task, step);
        this.journalGen.set(task, (this.journalGen.get(task) ?? 0) + 1);
        this.undoReports = { ...this.undoReports, [task]: out.report };
        this.journals = { ...this.journals, [task]: out.journal };
      } finally {
        this.invalidate('history', 'status');
        await this.flush();
      }
    });
  }

  stopTask(task: string): Promise<Result> {
    return this.guarded(`stop:${task}`, async () => {
      await this.backend.stopTask(task);
      this.invalidate('history', 'status', 'approvals');
      await this.flush();
    });
  }

  /** Continue on a paused task: it goes on as after a message in the chat. */
  resumeTask(task: string): Promise<Result> {
    return this.guarded(`resume:${task}`, async () => {
      try {
        await this.backend.resumeTask(task);
      } finally {
        this.invalidate('history', 'status');
        await this.flush();
      }
    });
  }

  /** Stops one running call of a tool server; the task goes on. */
  /**
   * Looks up a program typed by name alone. The path found, null when there
   * is none, or the failure. The form shows it; nothing is filled in or saved.
   */
  async findProgram(name: string): Promise<{ ok: true; path: string | null } | { ok: false; error: AppFailure }> {
    let path: string | null = null;
    const r = await this.guarded('find-program', async () => {
      path = await this.backend.findProgram(name);
    });
    return r.ok ? { ok: true, path } : r;
  }

  stopCall(task: string, callId: string): Promise<Result> {
    return this.guarded(`stop-call:${task}:${callId}`, () => this.backend.stopCall(task, callId));
  }

  retryStart(): Promise<Result> {
    return this.guarded('retry', async () => {
      this.engine = await this.backend.retryStart();
      if (this.engine.state === 'running') await this.reload();
    });
  }

  /**
   * Answers the close question. With `remember`, the answer is what closing
   * the window does from now on, until it is changed in Settings.
   */
  answerClose(choice: 'hide' | 'quit', remember: boolean): Promise<Result> {
    return this.guarded('close', async () => {
      await this.backend.answerClose(choice, remember);
      this.closeAsked = false;
      if (remember) this.closeWindow = choice === 'hide' ? 'tray' : 'quit';
    });
  }

  /** Closes the close question: the window stays open and nothing is kept. */
  cancelClose(): void {
    if (this.busy.has('close')) return;
    this.closeAsked = false;
  }

  /** Turns starting at sign-in on or off; keeps what Windows then says. */
  setStartAtLogin(on: boolean): Promise<Result> {
    return this.guarded('settings', async () => {
      this.startAtLogin = await this.backend.setStartAtLogin(on);
    });
  }

  /** Sets whether Galamay starts in the tray when Windows starts it. */
  setStartInTray(value: boolean): Promise<Result> {
    return this.guarded('settings', async () => {
      await this.backend.setStartInTray(value);
      this.startInTray = value;
    });
  }

  /** Changes the language. The window loads again in it: nothing is lost, as everything it shows is kept outside it. */
  async setLanguage(value: string | null, again: () => void = () => location.reload()): Promise<Result> {
    const r = await this.guarded('language', () => this.backend.setLanguage(value));
    if (r.ok) {
      this.language = value;
      again();
    }
    return r;
  }

  /** Changes how the window looks. It changes at once, and goes back if it could not be saved. */
  async setLook(change: Partial<Look>): Promise<Result> {
    const before = this.look;
    this.look = { ...before, ...change };
    applyLook(this.look);
    const r = await this.guarded('look', () => this.backend.setLook(this.look));
    if (!r.ok) {
      this.look = before;
      applyLook(before);
    }
    return r;
  }

  /** Reads where an update stands; later news comes as events. */
  async loadUpdate(): Promise<void> {
    try {
      this.update = await this.backend.updateState();
    } catch {
      // The page then says nothing about updates.
    }
  }

  lookForUpdate(): Promise<Result> {
    return this.guarded('update', () => this.backend.lookForUpdate());
  }

  installUpdate(version: string): Promise<Result> {
    return this.guarded('update', () => this.backend.installUpdate(version));
  }

  setLookForUpdates(value: boolean): Promise<Result> {
    return this.guarded('look-for-updates', async () => {
      await this.backend.setLookForUpdates(value);
      this.lookForUpdates = value;
    });
  }

  /** The buttons and the empty part of the window's title bar. Returns whether the window fills the screen. */
  async windowControl(action: WindowAction): Promise<boolean> {
    try {
      return await this.backend.windowControl(action);
    } catch (e) {
      this.notice(spoken(e).message);
      return false;
    }
  }

  /** The approval mode in force, or null while the engine is not running. */
  get mode(): ApprovalMode | null {
    return this.status?.mode ?? null;
  }

  /** Sets the approval mode. The engine says which mode is in force. */
  setMode(mode: ApprovalMode): Promise<Result> {
    return this.guarded('mode', async () => {
      const now = await this.backend.setMode(mode);
      if (this.status) this.status = { ...this.status, mode: now };
      this.modeNote = null;
      if (now === 'bypass') this.openOffer = false;
    });
  }

  /** How many waiting calls a raise to `mode` would let run, or null when that is not known. */
  async modeWouldRun(mode: ApprovalMode): Promise<number | null> {
    try {
      return await this.backend.modeWouldRun(mode);
    } catch {
      return null;
    }
  }

  /** Yes to the offer made to a copy that was set up before 0.5: nothing asks, and commands are on where the AI may write. */
  takeOpenDefaults(): Promise<Result> {
    return this.guarded('mode', async () => {
      try {
        const now = await this.backend.takeOpenDefaults();
        if (this.status) this.status = { ...this.status, mode: now };
        this.openOffer = false;
      } finally {
        this.invalidate('scopes', 'status', 'approvals');
        await this.flush();
      }
    });
  }

  /** No to that offer. */
  async dismissOpenOffer(): Promise<void> {
    this.openOffer = false;
    try {
      await this.backend.dismissOpenOffer();
    } catch {
      // Seen here; at worst it is made once more after a restart.
    }
  }

  /** What was set up by itself has been seen. */
  async dismissFirstSetup(): Promise<void> {
    this.firstSetup = null;
    try {
      await this.backend.dismissFirstSetup();
    } catch {
      // Seen here; at worst it shows once more after a restart.
    }
  }

  /** Stops every open task and every program the AI started. */
  stopAll(): Promise<Result> {
    return this.guarded('stop-all', async () => {
      try {
        await this.backend.stopAll();
      } finally {
        this.invalidate('history', 'status', 'approvals', 'processes');
        await this.flush();
      }
    });
  }

  /** Opens the page one of the AI's programs serves. */
  openPort(port: number): Promise<Result> {
    return this.guarded(`port:${String(port)}`, () => this.backend.openPort(port));
  }

  /** Reads the task list an ended task left. */
  async loadTaskTodo(task: string): Promise<void> {
    try {
      const list = await this.backend.taskTodo(task);
      this.taskTodos = { ...this.taskTodos, [task]: list };
    } catch {
      // The details then show the task without its list.
    }
  }

  /** A folder dropped on the window: Folders shows it and asks nothing the picker would not. */
  dropped(path: string): void {
    if (this.closeAsked || this.quitAsked) return;
    this.droppedFolder = path;
    this.screen = 'folders';
  }

  /** Leads to a task's details in History. */
  showTask(task: string): void {
    this.openedTask = task;
    this.screen = 'history';
  }

  /** Leads to a program's row on Running. */
  showProcess(id: string): void {
    this.openedProcess = id;
    this.screen = 'processes';
  }

  /** Sets whether a Windows notification says, while the window is hidden, how many changes wait. */
  setNotifyWhenHidden(value: boolean): Promise<Result> {
    return this.guarded('settings', async () => {
      await this.backend.setNotifyWhenHidden(value);
      this.notifyWhenHidden = value;
    });
  }

  /** Sets what closing the window does (the Settings screen). */
  setCloseWindow(value: CloseWindow): Promise<Result> {
    return this.guarded('settings', async () => {
      await this.backend.setCloseWindow(value);
      this.closeWindow = value;
    });
  }

  quit(): Promise<Result> {
    return this.guarded('quit', () => this.backend.quitApp());
  }

  // ------------------------------------------------------------------
  // Commands and processes

  /** The AI's processes that run now. */
  get runningProcesses(): ProcessInfo[] {
    return this.processes.filter((p) => p.running && !p.earlier);
  }

  /** Turns commands on or off for a granted read and write folder. */
  setCommands(path: string, on: boolean): Promise<Result> {
    return this.guarded(`commands:${path}`, async () => {
      const v = await this.backend.setCommands(path, on);
      this.scopes = this.scopes.map((s) => (s.path === path ? v : s));
      this.invalidate('scopes');
    });
  }

  /** Runs an action on a process, then reloads the list. */
  private processAction(id: string, f: () => Promise<void>): Promise<Result> {
    return this.guarded(`process:${id}`, async () => {
      await f();
      this.invalidate('processes');
      await this.flush();
    });
  }

  /** Stops one of the AI's watches, then reloads the list. */
  stopWatch(id: string): Promise<Result> {
    return this.guarded(`watch:${id}`, async () => {
      await this.backend.stopWatch(id);
      this.invalidate('watches');
      await this.flush();
    });
  }

  stopProcess(id: string): Promise<Result> {
    return this.processAction(id, () => this.backend.stopProcess(id));
  }

  restartProcess(id: string): Promise<Result> {
    return this.processAction(id, () => this.backend.restartProcess(id));
  }

  tellAboutProcess(id: string, note: string): Promise<Result> {
    return this.processAction(id, () => this.backend.tellAboutProcess(id, note));
  }

  moreTime(id: string, secs: number): Promise<Result> {
    return this.processAction(id, () => this.backend.moreTime(id, secs));
  }

  toBackground(id: string): Promise<Result> {
    return this.processAction(id, () => this.backend.toBackground(id));
  }

  /** Sets, or with null removes, a process's time limit, counted from its start. */
  setProcessLimit(id: string, secs: number | null): Promise<Result> {
    return this.processAction(id, () => this.backend.setProcessLimit(id, secs));
  }

  /** Changes some of the process settings; keeps those the engine then has. */
  setProcessSettings(change: Partial<ProcessSettings>): Promise<Result> {
    return this.guarded('process-settings', async () => {
      if (!this.processSettings) throw new AppFailure('engine_down', tr('The settings for commands can be changed while Galamay runs.'));
      this.processSettings = await this.backend.setProcessSettings({ ...this.processSettings, ...change });
    });
  }

  /** "Clear now": deletes the logs of every process not running; says how many files. */
  async clearProcessLogs(): Promise<{ ok: true; files: number } | { ok: false; error: AppFailure }> {
    let files = 0;
    const r = await this.guarded('clear-logs', async () => {
      files = await this.backend.clearProcessLogs();
    });
    return r.ok ? { ok: true, files } : r;
  }

  openProcessLog(p: ProcessInfo): Promise<Result> {
    return this.guarded(`log:${p.task}:${String(p.step)}`, () => this.backend.openProcessLog(p.task, p.step));
  }

  // ------------------------------------------------------------------
  // Tool servers and attachments

  /** Reads the tool servers' settings and how each is doing. */
  async loadServers(): Promise<void> {
    try {
      const [config, servers] = await Promise.all([this.backend.mcpConfig(), this.backend.mcpServers()]);
      this.mcpConfig = config;
      this.servers = servers;
      this.serversError = null;
    } catch (e) {
      this.serversError = spoken(e).message;
      this.servers ??= [];
    }
  }

  /** Reads the sites the extension supports and the chat tabs it reported, with the newest site check of each tab. */
  async loadSites(): Promise<void> {
    try {
      const view = await this.backend.sitesOverview();
      this.sites = view;
      this.takeProbes(view.probes);
    } catch {
      // Nothing to show without an engine: the screen says no browser is connected.
      this.sites ??= { sites: [], chats: [], probes: [] };
    }
  }

  /** Opens a new chat of a site in the user's browser. Only the site's id goes to the app; the address is the app's own. */
  openSite(site: string): Promise<Result> {
    return this.guarded(`open-site:${site}`, async () => {
      await this.backend.openSite(site);
    });
  }

  /** The chat tab as the extension last reported it, or null. */
  chatOf(tab: number | null | undefined): ChatView | null {
    if (tab === null || tab === undefined) return null;
    return this.sites?.chats.find((c) => c.tab === tab && c.present) ?? null;
  }

  /** Looks which of the ready-made connections' programs are on this computer. */
  async detectPrograms(): Promise<void> {
    try {
      this.programsFound = await this.backend.detectPrograms();
    } catch {
      // The page is then in its own order, with no program marked.
    }
  }

  /** Saves the whole set of tool servers; the engine checks it first. */
  saveServers(config: McpConfig): Promise<Result> {
    return this.guarded('servers', async () => {
      await this.backend.setMcpConfig(config);
      this.mcpConfig = config;
      await this.loadServers();
    });
  }

  reconnectServer(name: string): Promise<Result> {
    return this.guarded(`server:${name}`, async () => {
      await this.backend.reconnectMcpServer(name);
      await this.loadServers();
    });
  }

  /** Asks where a tool server signs in. The list is read again either way: a failure shows there too. */
  async prepareSignIn(name: string): Promise<{ ok: true; plan: SignInPlan } | { ok: false; error: AppFailure }> {
    const got: SignInPlan[] = [];
    const r = await this.guarded(`sign-in:${name}`, async () => {
      got.push(await this.backend.prepareSignIn(name));
    });
    await this.loadServers();
    const plan = got[0];
    if (r.ok && plan) return { ok: true, plan };
    return r.ok ? { ok: false, error: new AppFailure('failed', tr('The sign-in could not be prepared.')) } : r;
  }

  async startSignIn(name: string, clientId: string, clientSecret: string, acceptApart: boolean): Promise<Result> {
    const r = await this.guarded(`sign-in:${name}`, () =>
      this.backend.startSignIn(name, clientId.trim() || null, clientSecret.trim() || null, acceptApart),
    );
    await this.loadServers();
    return r;
  }

  cancelSignIn(name: string): Promise<Result> {
    return this.guarded(`sign-in:${name}`, async () => {
      await this.backend.cancelSignIn(name);
      await this.loadServers();
    });
  }

  async signOutServer(name: string): Promise<{ ok: true; note: string | null } | { ok: false; error: AppFailure }> {
    let note: string | null = null;
    const r = await this.guarded(`sign-in:${name}`, async () => {
      const told = await this.backend.signOutServer(name);
      note = told === null ? null : say(told);
    });
    await this.loadServers();
    return r.ok ? { ok: true, note } : r;
  }

  setAttachmentSettings(change: Partial<AttachmentSettings>): Promise<Result> {
    return this.guarded('attachments', async () => {
      if (!this.attachmentSettings) throw new AppFailure('engine_down', tr('These can be changed while Galamay runs.'));
      this.attachmentSettings = await this.backend.setAttachmentSettings({ ...this.attachmentSettings, ...change });
    });
  }

  /** Changes the settings for instruction files and skills; the engine returns those in force. */
  setWorkstyleSettings(change: Partial<WorkStyleSettings>): Promise<Result> {
    return this.guarded('workstyle', async () => {
      if (!this.workstyleSettings) throw new AppFailure('engine_down', tr('This can be changed while Galamay runs.'));
      this.workstyleSettings = await this.backend.setWorkstyleSettings({ ...this.workstyleSettings, ...change });
      if (this.skills !== null) await this.loadSkills();
    });
  }

  /** Reads the skill folders again. */
  async loadSkills(): Promise<void> {
    try {
      this.skills = await this.backend.skills();
      this.skillsError = null;
    } catch (e) {
      this.skillsError = spoken(e).message;
      this.skills ??= [];
    }
  }

  /** Switches one skill on or off; nothing but the name is kept. */
  setSkillOn(name: string, on: boolean): Promise<Result> {
    const off = (this.workstyleSettings?.disabled_skills ?? []).filter((n) => n !== name);
    if (!on) off.push(name);
    return this.setWorkstyleSettings({ disabled_skills: off.sort() });
  }

  /** Reads the user's own commands again. Left unknown when that fails, as with the prompts. */
  async loadMyCommands(): Promise<void> {
    try {
      this.myCommands = await this.backend.myCommands();
      this.myCommandsError = null;
    } catch (e) {
      this.myCommandsError = spoken(e).message;
    }
  }

  setMyCommands(list: SavedCommand[]): Promise<Result> {
    return this.guarded('my-commands', async () => {
      await this.backend.setMyCommands(list);
      this.myCommands = list;
    });
  }

  /** Reads the user's hooks again. Left unknown when that fails, as with the prompts. */
  async loadHooks(): Promise<void> {
    try {
      const list = await this.backend.hooks();
      this.hooks = list.hooks;
      this.hooksLost = list.lost;
      this.hooksError = null;
    } catch (e) {
      this.hooksError = spoken(e).message;
    }
  }

  setHooks(list: SavedHook[]): Promise<Result> {
    return this.guarded('hooks', async () => {
      await this.backend.setHooks(list);
      this.hooks = list;
      this.hooksLost = null;
    });
  }

  /** Reads the roles again. Left unknown when that fails, as with the prompts. */
  async loadRoles(): Promise<void> {
    try {
      this.roles = await this.backend.roles();
      this.rolesError = null;
    } catch (e) {
      this.rolesError = spoken(e).message;
    }
  }

  setRoles(list: Role[]): Promise<Result> {
    return this.guarded('roles', async () => {
      await this.backend.setRoles(list);
      this.roles = list;
    });
  }

  /** Reads the saved prompts again. Left unknown when that fails, so a save never replaces prompts not shown. */
  async loadPrompts(): Promise<void> {
    try {
      this.prompts = await this.backend.prompts();
      this.promptsError = null;
    } catch (e) {
      this.promptsError = spoken(e).message;
    }
  }

  setPrompts(list: SavedPrompt[]): Promise<Result> {
    return this.guarded('prompts', async () => {
      await this.backend.setPrompts(list);
      this.prompts = list;
    });
  }

  /** Reads the scheduled messages and process updates again. */
  async loadUnattended(): Promise<void> {
    try {
      this.unattended = await this.backend.unattended();
      this.unattendedError = null;
    } catch (e) {
      this.unattendedError = spoken(e).message;
    }
  }

  private unattendedChange(key: string, f: () => Promise<unknown>): Promise<Result> {
    return this.guarded(key, async () => {
      try {
        await f();
      } finally {
        await this.loadUnattended();
      }
    });
  }

  saveSchedule(draft: ScheduleDraft): Promise<Result> {
    return this.unattendedChange('schedules', () => this.backend.saveSchedule(draft));
  }

  removeSchedule(id: string): Promise<Result> {
    return this.unattendedChange(`schedule:${id}`, () => this.backend.removeSchedule(id));
  }

  pauseSchedule(id: string, paused: boolean): Promise<Result> {
    return this.unattendedChange(`schedule:${id}`, () => this.backend.pauseSchedule(id, paused));
  }

  runScheduleNow(id: string): Promise<Result> {
    return this.unattendedChange(`schedule:${id}`, () => this.backend.runScheduleNow(id));
  }

  setAwayUpdates(chat: string, on: boolean): Promise<Result> {
    return this.unattendedChange(`away:${chat}`, () => this.backend.setAwayUpdates(chat, on));
  }

  setMayAsk(chat: string, on: boolean): Promise<Result> {
    return this.unattendedChange(`may-ask:${chat}`, () => this.backend.setMayAsk(chat, on));
  }

  setTakesWork(chat: string, on: boolean): Promise<Result> {
    return this.unattendedChange(`takes-work:${chat}`, () => this.backend.setTakesWork(chat, on));
  }

  openSkillsFolder(): Promise<Result> {
    return this.guarded('open-skills', () => this.backend.openSkillsFolder());
  }

  openSkillFolder(folder: string): Promise<Result> {
    return this.guarded(`open-skill:${folder}`, () => this.backend.openSkillFolder(folder));
  }

  /** The user-wide instructions as written. */
  async readUserInstructions(): Promise<{ ok: true; text: string } | { ok: false; error: AppFailure }> {
    try {
      return { ok: true, text: await this.backend.userInstructions() };
    } catch (e) {
      return { ok: false, error: spoken(e) };
    }
  }

  saveUserInstructions(text: string): Promise<Result> {
    return this.guarded('user-instructions', () => this.backend.setUserInstructions(text));
  }

  openUserInstructions(): Promise<Result> {
    return this.guarded('user-instructions', () => this.backend.openUserInstructions());
  }

  /** Reads the web settings. */
  async loadWebSettings(): Promise<void> {
    try {
      this.webSettings = await this.backend.webSettings();
    } catch {
      // Keep what was shown.
    }
  }

  /** Changes the web settings. Only this window can; the engine refuses an entry that is not a host name. */
  setWebSettings(change: Partial<WebSettings>): Promise<Result> {
    return this.guarded('web', async () => {
      if (!this.webSettings) throw new AppFailure('engine_down', tr('This can be changed while Galamay runs.'));
      this.webSettings = await this.backend.setWebSettings({ ...this.webSettings, ...change });
    });
  }

  /** Tells the user a note the app returned when a choice could not be kept, then reads the changed parts again. */
  private async afterAccessChange(note: string | null): Promise<void> {
    if (note) this.notice(say(note));
    this.invalidate('status', 'access');
    await this.flush();
  }

  /** Sets the level of chats that have none of their own. Only the user does this, here. */
  setDefaultAccess(level: AccessLevel): Promise<Result> {
    return this.guarded('access:default', async () => {
      await this.afterAccessChange(await this.backend.setDefaultAccess(level));
    });
  }

  /** Sets the level of one chat. */
  setChatAccess(chat: string, level: AccessLevel): Promise<Result> {
    return this.guarded(`access:${chat}`, async () => {
      await this.afterAccessChange(await this.backend.setChatAccess(chat, level));
    });
  }

  /** Switches a group of tools on or off in one chat. */
  setChatTools(chat: string, group: ToolGroup, on: boolean): Promise<Result> {
    return this.guarded(`access:${chat}`, async () => {
      await this.afterAccessChange(await this.backend.setChatTools(chat, group, on));
    });
  }

  /** Gives a chat a role, or with null takes it away. */
  setChatRole(chat: string, role: string | null): Promise<Result> {
    return this.guarded(`access:${chat}`, async () => {
      await this.afterAccessChange(await this.backend.setChatRole(chat, role));
    });
  }

  /** Turns plan mode on or off in one chat. */
  setPlanMode(chat: string, on: boolean): Promise<Result> {
    return this.guarded(`access:${chat}`, async () => {
      await this.afterAccessChange(await this.backend.setPlanMode(chat, on));
    });
  }

  /** Approves or rejects a plan; a rejection can carry a note for the AI. */
  answerPlan(chat: string, seq: number, approve: boolean, note: string | null): Promise<Result> {
    return this.guarded(`plan:${chat}`, async () => {
      await this.afterAccessChange(await this.backend.answerPlan(chat, seq, approve, note));
    });
  }

  /** Sets the size of a result for one site, or with null puts it back to the site's default. */
  setSiteResultChars(site: string, chars: number | null): Promise<Result> {
    return this.guarded(`site:${site}`, async () => {
      this.siteSizes = await this.backend.setSiteResultChars(site, chars);
    });
  }

  /** The level of chats that have none of their own. */
  get defaultAccess(): AccessLevel {
    return this.status?.default_access ?? 'full';
  }

  /** Sets whether values that look like secrets are masked in what is typed into a chat. */
  setSafetySettings(change: Partial<SafetySettings>): Promise<Result> {
    return this.guarded('safety', async () => {
      if (!this.safetySettings) throw new AppFailure('engine_down', tr('This can be changed while Galamay runs.'));
      this.safetySettings = await this.backend.setSafetySettings({ ...this.safetySettings, ...change });
    });
  }

  /** Adds a rule to the Auto allow-list from what the user wrote on the Permissions page. */
  addCommandRule(draft: RuleDraft): Promise<Result> {
    return this.guarded('rules', async () => {
      const rule = await this.backend.addCommandRule(draft);
      this.commandRules = [...this.commandRules.filter((r) => r.id !== rule.id), rule];
    });
  }

  /** Removes a rule; a command Auto mode let through under it is asked again. */
  removeCommandRule(id: string): Promise<Result> {
    return this.guarded('rules', async () => {
      try {
        await this.backend.removeCommandRule(id);
      } finally {
        this.commandRules = await this.backend.commandRules();
        this.invalidate('approvals');
        await this.flush();
      }
    });
  }

  /**
   * Makes a rule from the command on screen, for the user's click on "Always
   * allow ...". Only the rule: the command itself is answered apart.
   */
  allowAlways(task: string, call: CallPreview, anyArgs: boolean): Promise<Result> {
    return this.guarded(`rule:${task}`, async () => {
      const rule = await this.backend.allowCommandAlways(task, call.call_id, call.preview, anyArgs);
      this.commandRules = [...this.commandRules.filter((r) => r.id !== rule.id), rule];
    });
  }

  /** Turns optional tool groups on or off. Every group starts off. */
  setExtraTools(change: Partial<ExtraTools>): Promise<Result> {
    return this.guarded('extra-tools', async () => {
      if (!this.extraTools) throw new AppFailure('engine_down', tr('This can be changed while Galamay runs.'));
      this.extraTools = await this.backend.setExtraTools({ ...this.extraTools, ...change });
    });
  }

  /** The open windows to pick from for a screenshot. */
  captureWindows(): Promise<WindowChoice[]> {
    return this.backend.captureWindows();
  }

  /** Picks the window for a waiting screenshot call; the request then comes again with its picture. */
  chooseWindow(task: string, callId: string, window: number): Promise<Result> {
    return this.guarded(`window:${task}`, async () => {
      await this.backend.chooseWindow(task, callId, window);
    });
  }

  /**
   * Changes the control server. The status that comes back, with its address
   * and token while the server runs, is what the window then shows.
   */
  setControlSettings(change: Partial<ControlSettings>): Promise<Result> {
    return this.guarded('control', async () => {
      if (!this.control) throw new AppFailure('engine_down', tr('This can be changed while Galamay runs.'));
      const { enabled, allow_send, allow_mode_switch } = this.control;
      this.control = await this.backend.setControlSettings({ enabled, allow_send, allow_mode_switch, ...change });
    });
  }

  /** Turns the tool server on or off. */
  setToolServer(on: boolean): Promise<Result> {
    return this.changeToolServer(() => this.backend.setToolServer(on));
  }

  newToolServerPort(): Promise<Result> {
    return this.changeToolServer(() => this.backend.newToolServerPort());
  }

  newToolServerToken(): Promise<Result> {
    return this.changeToolServer(() => this.backend.newToolServerToken());
  }

  disconnectProgram(id: string): Promise<Result> {
    return this.changeToolServer(() => this.backend.disconnectProgram(id));
  }

  /** The tool server's token, for Show and Copy; it is not kept here. */
  async toolServerToken(): Promise<{ ok: true; token: string } | { ok: false; error: AppFailure }> {
    try {
      return { ok: true, token: await this.backend.toolServerToken() };
    } catch (e) {
      return { ok: false, error: spoken(e) };
    }
  }

  private changeToolServer(f: () => Promise<ToolServerView>): Promise<Result> {
    return this.guarded('tool-server', async () => {
      const view = await f();
      // What was asked before this answer is older than it.
      this.bump(['tools']);
      this.toolServer = view;
    });
  }

  /** Tries what Galamay needs; the lines are kept in `selfCheck`. */
  runSelfCheck(): Promise<Result> {
    return this.guarded('self-check', async () => {
      this.selfCheck = await this.backend.selfCheck();
    });
  }

  /**
   * Asks a chat's page whether it looks the way Galamay expects. `report` is
   * the answer, or null when none came; it is also kept as the tab's newest.
   */
  async checkSite(tab: number): Promise<{ ok: true; report: ProbeReport | null } | { ok: false; error: AppFailure }> {
    let report: ProbeReport | null = null;
    const r = await this.guarded(`probe:${String(tab)}`, async () => {
      report = await this.backend.probeChat(tab);
      if (report) this.takeProbes([report]);
    });
    return r.ok ? { ok: true, report } : r;
  }

  /** Quits after the question about running processes. */
  confirmQuit(): Promise<Result> {
    return this.guarded('quit', async () => {
      await this.backend.quitApp(true);
      this.quitAsked = false;
    });
  }

  /** Closes the question about quitting: nothing stops and Galamay keeps running. */
  cancelQuit(): void {
    if (this.busy.has('quit')) return;
    this.quitAsked = false;
  }

  /** Calls waiting for an answer, across tasks. */
  get waitingCount(): number {
    return this.approvals.reduce((n, p) => n + p.calls.length, 0);
  }

  /** The history row of a task, if known. */
  task(task: string): HistoryRow | undefined {
    return this.history.find((h) => h.task === task);
  }
}

/** A call's key that stays the same when its preview changes. */
function callKey(task: string, callId: string): string {
  return JSON.stringify([task, callId]);
}
