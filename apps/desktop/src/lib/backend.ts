// The window's only way to reach the app: the Tauri commands declared in
// src-tauri/src/commands.rs. The interface lets the unit tests stand in for
// the app.

import { Channel, invoke } from '@tauri-apps/api/core';
import { tr } from '../generated/i18n/tr.ts';
import type {
  Look,
  NativeWords,
  UpdateView,
  WindowAction,
  AccessLevel,
  ToolGroup,
  CheckLine,
  ChatAccess,
  PendingPlan,
  SiteSize,
  ApprovalMode,
  AttachmentSettings,
  CommandRule,
  ControlSettings,
  ControlStatus,
  ToolServerView,
  McpConfig,
  SignInPlan,
  ProbeReport,
  SitesView,
  RuleDraft,
  SafetySettings,
  WebSettings,
  ExtraTools,
  WindowChoice,
  ServerStatus,
  OutputPage,
  ProcessInfo,
  ProcessSettings,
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
  TodoList,
  ChatInstructions,
  Role, SavedCommand, HookList, SavedHook, SavedPrompt, ScheduleDraft, Unattended,
  SkillInfo,
  WorkStyleSettings,
  WatchInfo,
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
  /** Ends a pairing lock early; true when one was running. */
  unlockPairing(): Promise<boolean>;
  unpair(): Promise<boolean>;
  /** Names the pairing, or with null takes the name away; returns the name in force. */
  renamePairing(name: string | null): Promise<string | null>;
  /** The AI's task list of each chat. */
  todoLists(): Promise<TodoList[]>;
  /** The AI's running watches on files and folders. */
  watches(): Promise<WatchInfo[]>;
  /** Stops one of the AI's watches. */
  stopWatch(id: string): Promise<void>;
  pickFolder(): Promise<string | null>;
  addFolder(path: string, access: Access): Promise<ScopeView>;
  /** With `commands`, a change to read and write sets them in the same step. */
  setFolderAccess(path: string, access: Access, commands?: boolean): Promise<ScopeView>;
  removeFolder(path: string): Promise<ScopeRemoval>;
  /** What removing a folder would change; changes nothing. */
  folderRemoval(path: string): Promise<ScopeRemoval>;
  /** How many waiting calls a raise to this mode would let run. */
  modeWouldRun(mode: ApprovalMode): Promise<number>;
  decide(input: DecideInput): Promise<void>;
  undo(task: string, step: number | null): Promise<UndoOutcome>;
  stopTask(task: string): Promise<void>;
  /** Continue on a paused task. */
  resumeTask(task: string): Promise<void>;
  /** Stops one running call of a tool server; the task goes on. */
  stopCall(task: string, callId: string): Promise<void>;
  /** Where a program typed by name alone is found, or null. Saves and starts nothing. */
  findProgram(name: string): Promise<string | null>;
  retryStart(): Promise<EngineView>;
  answerClose(choice: 'hide' | 'quit', remember: boolean): Promise<void>;
  setCloseWindow(value: CloseWindow): Promise<void>;
  setStartAtLogin(on: boolean): Promise<boolean>;
  setStartInTray(value: boolean): Promise<void>;
  setNotifyWhenHidden(value: boolean): Promise<void>;
  /** The language chosen for the window; null follows the system's. */
  language(): Promise<string | null>;
  setLanguage(value: string | null): Promise<void>;
  /** Says which language the window shows, with the words for the tray and the notifications (none: English). */
  useLanguage(code: string, words: NativeWords | null): Promise<void>;
  /** Sets how the window looks. */
  setLook(value: Look): Promise<void>;
  /** A button or a drag of the window's own title bar; returns whether the window now fills the screen. */
  windowControl(action: WindowAction): Promise<boolean>;
  updateState(): Promise<UpdateView>;
  /** Asks GitHub now whether a newer version exists. */
  lookForUpdate(): Promise<void>;
  /** Installs the version the user was shown: it closes Galamay, and the installer opens it again. */
  installUpdate(version: string): Promise<void>;
  setLookForUpdates(value: boolean): Promise<void>;
  /** Sets the approval mode; returns the mode in force. */
  setMode(mode: ApprovalMode): Promise<ApprovalMode>;
  /** Yes to the offer: nothing asks from now on, and commands are on in every folder the AI may write in. Returns the mode in force. */
  takeOpenDefaults(): Promise<ApprovalMode>;
  /** No to the offer; it is not made again. */
  dismissOpenOffer(): Promise<void>;
  /** What a new copy set up by itself was seen. */
  dismissFirstSetup(): Promise<void>;
  /** Stops every task that is open and every program the AI started. */
  stopAll(): Promise<void>;
  /** Opens http://localhost:<port> in the default browser, for a port one of the AI's programs listens on. */
  openPort(port: number): Promise<void>;
  /** The AI's task list as this task left it. */
  taskTodo(task: string): Promise<TodoList | null>;
  /** Which of the ready-made connections' programs are on this computer, by their id. */
  detectPrograms(): Promise<Record<string, boolean>>;
  /** Quits; unless `confirmed`, the app first asks the window when the AI's processes run. */
  quitApp(confirmed?: boolean): Promise<void>;
  setCommands(path: string, on: boolean): Promise<ScopeView>;
  processes(): Promise<ProcessInfo[]>;
  processOutput(id: string, from: number, max: number): Promise<OutputPage>;
  stopProcess(id: string): Promise<void>;
  /** Stops the process if it runs, then starts it again as the same process. */
  restartProcess(id: string): Promise<void>;
  /** Sends a message about a process into the chat that started it; an empty note asks the AI to look at it. */
  tellAboutProcess(id: string, note: string): Promise<void>;
  moreTime(id: string, secs: number): Promise<void>;
  toBackground(id: string): Promise<void>;
  setProcessLimit(id: string, secs: number | null): Promise<void>;
  setProcessSettings(settings: ProcessSettings): Promise<ProcessSettings>;
  clearProcessLogs(): Promise<number>;
  openProcessLog(task: string, step: number): Promise<void>;
  /** Opens the project's page in the default browser. */
  openProjectPage(): Promise<void>;
  openNewestRelease(): Promise<void>;
  /** Shows the folder a browser loads the extension from. */
  openExtensionFolder(): Promise<void>;
  mcpConfig(): Promise<McpConfig>;
  setMcpConfig(config: McpConfig): Promise<void>;
  mcpServers(): Promise<ServerStatus[]>;
  reconnectMcpServer(name: string): Promise<void>;
  /** Where a tool server's sign-in would go. */
  prepareSignIn(name: string): Promise<SignInPlan>;
  /** Opens the prepared sign-in in the browser. */
  startSignIn(name: string, clientId: string | null, clientSecret: string | null, acceptApart: boolean): Promise<void>;
  cancelSignIn(name: string): Promise<void>;
  /** Deletes the sign-in; returns what could not be done at the service. */
  signOutServer(name: string): Promise<string | null>;
  setAttachmentSettings(settings: AttachmentSettings): Promise<AttachmentSettings>;
  webSettings(): Promise<WebSettings>;
  /** Sets the web settings; returns those in force. A host that is not a name is refused. */
  setWebSettings(settings: WebSettings): Promise<WebSettings>;
  /** Sets whether values that look like secrets are masked; returns the settings in force. */
  setSafetySettings(settings: SafetySettings): Promise<SafetySettings>;
  /** Sets which optional tool groups are on; returns those in force. */
  setExtraTools(settings: ExtraTools): Promise<ExtraTools>;
  /** The open windows the user can pick for a screenshot. */
  captureWindows(): Promise<WindowChoice[]>;
  /** The user's pick of a window for a waiting screenshot call. */
  chooseWindow(task: string, callId: string, window: number): Promise<void>;
  /** Sets the control server; returns its status read again, with the endpoint while it runs. */
  setControlSettings(settings: ControlSettings): Promise<ControlStatus>;
  /** The tool server for other programs and who is connected to it. */
  toolServer(): Promise<ToolServerView>;
  setToolServer(on: boolean): Promise<ToolServerView>;
  newToolServerPort(): Promise<ToolServerView>;
  /** The tool server's token, only for Show and Copy. */
  toolServerToken(): Promise<string>;
  newToolServerToken(): Promise<ToolServerView>;
  disconnectProgram(id: string): Promise<ToolServerView>;
  /** Asks a chat's page whether it looks as expected; null when no answer came. */
  selfCheck(): Promise<CheckLine[]>;
  probeChat(tab: number): Promise<ProbeReport | null>;
  /** Sets the instruction files and skills settings; returns those in force. */
  setWorkstyleSettings(settings: WorkStyleSettings): Promise<WorkStyleSettings>;
  /** Every skill folder found, with whether it can be used and why not. */
  skills(): Promise<SkillInfo[]>;
  /** Opens the folder of the user's own skills in Explorer. */
  openSkillsFolder(): Promise<void>;
  /** Opens the folder of one listed skill in Explorer. */
  openSkillFolder(folder: string): Promise<void>;
  /** The user's own commands, in their order. */
  myCommands(): Promise<SavedCommand[]>;
  /** The user's roles, in their order. */
  roles(): Promise<Role[]>;
  /** Replaces the roles; a chat that has one keeps it as it was given. */
  setRoles(roles: Role[]): Promise<void>;
  /** Replaces the user's own commands. */
  setMyCommands(commands: SavedCommand[]): Promise<void>;
  /** The user's hooks, in the order they run. */
  hooks(): Promise<HookList>;
  /** Replaces the user's hooks. */
  setHooks(hooks: SavedHook[]): Promise<void>;
  /** The user's saved prompts, in their order. */
  prompts(): Promise<SavedPrompt[]>;
  /** Replaces the saved prompts; the chats get them at once. */
  setPrompts(prompts: SavedPrompt[]): Promise<void>;
  /** The scheduled messages and the chats with process updates. */
  unattended(): Promise<Unattended>;
  /** Makes or changes a scheduled message; returns its id. */
  saveSchedule(draft: ScheduleDraft): Promise<string>;
  removeSchedule(id: string): Promise<void>;
  /** Pauses a scheduled message, or lets it go on from now. */
  pauseSchedule(id: string, paused: boolean): Promise<void>;
  /** Sends a scheduled message now; returns once the page has answered. */
  runScheduleNow(id: string): Promise<void>;
  /** Switches telling the AI in a chat of ended processes. */
  setAwayUpdates(chat: string, on: boolean): Promise<void>;
  /** Lets the AI in a chat ask other chats, or no longer. */
  setMayAsk(chat: string, on: boolean): Promise<void>;
  /** Lets a chat take work from other chats, or no longer. */
  setTakesWork(chat: string, on: boolean): Promise<void>;
  /** The user-wide instructions as written. */
  userInstructions(): Promise<string>;
  /** Replaces the user-wide instructions; empty text removes the file. */
  setUserInstructions(text: string): Promise<void>;
  /** Opens the user-wide instruction file in Notepad. */
  openUserInstructions(): Promise<void>;
  /** What each chat was given at its start from instruction files and skills. */
  instructionUses(): Promise<ChatInstructions[]>;
  /** The chats and what may run in each. */
  chatAccess(): Promise<ChatAccess[]>;
  /** Plans that wait for the user's answer. */
  pendingPlans(): Promise<PendingPlan[]>;
  /** The size of a result for each site. */
  siteSizes(): Promise<SiteSize[]>;
  /** Sets the level of chats that have none of their own; a note comes back when it could not be kept. */
  setDefaultAccess(level: AccessLevel): Promise<string | null>;
  setChatAccess(chat: string, level: AccessLevel): Promise<string | null>;
  setChatTools(chat: string, group: ToolGroup, on: boolean): Promise<string | null>;
  setPlanMode(chat: string, on: boolean): Promise<string | null>;
  /** Gives a chat a role, or with null takes it away. */
  setChatRole(chat: string, role: string | null): Promise<string | null>;
  /** Approves or rejects a plan; a rejection can carry a note for the AI. */
  answerPlan(chat: string, seq: number, approve: boolean, note: string | null): Promise<string | null>;
  /** Sets the size of a result for one site, or with null puts it back; returns every site's size. */
  setSiteResultChars(site: string, chars: number | null): Promise<SiteSize[]>;
  /** The sites the extension supports and the chat tabs it reported. */
  sitesOverview(): Promise<SitesView>;
  /** Opens a new chat of a site in the default browser. Only the site's id is sent: the address is looked up and checked on the other side. */
  openSite(site: string): Promise<void>;
  /** The rules of the Auto allow-list. */
  commandRules(): Promise<CommandRule[]>;
  /** Adds a rule the user wrote; the engine checks it. */
  addCommandRule(draft: RuleDraft): Promise<CommandRule>;
  /** Removes a rule; says whether there was one. */
  removeCommandRule(id: string): Promise<boolean>;
  /** Makes a rule from the command on screen, for the user's click on "Always allow ...". */
  allowCommandAlways(task: string, callId: string, preview: string, anyArgs: boolean): Promise<CommandRule>;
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
      tr('Something went wrong inside Galamay. Try again; if it keeps happening, quit Galamay from the tray and start it again.'),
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
  unlockPairing: () => call('unlock_pairing'),
  unpair: () => call('unpair'),
  renamePairing: (name) => call('rename_pairing', { name }),
  todoLists: () => call('todo_lists'),
  watches: () => call('watches'),
  stopWatch: (id) => call('stop_watch', { id }),
  pickFolder: () => call('pick_folder'),
  addFolder: (path, access) => call('add_folder', { path, access }),
  setFolderAccess: (path, access, commands) => call('set_folder_access', { path, access, commands }),
  removeFolder: (path) => call('remove_folder', { path }),
  folderRemoval: (path) => call('folder_removal', { path }),
  modeWouldRun: (mode) => call('mode_would_run', { mode }),
  decide: (input) => call('decide', { input }),
  undo: (task, step) => call('undo', { task, step }),
  stopTask: (task) => call('stop_task', { task }),
  resumeTask: (task) => call('resume_task', { task }),
  stopCall: (task, callId) => call('stop_call', { task, call_id: callId }),
  findProgram: (name) => call('find_program', { name }),
  retryStart: () => call('retry_start'),
  answerClose: (choice, remember) => call('answer_close', { choice, remember }),
  setCloseWindow: (value) => call('set_close_window', { value }),
  setStartAtLogin: (on) => call('set_start_at_login', { on }),
  setStartInTray: (value) => call('set_start_in_tray', { value }),
  language: () => call('language'),
  setLanguage: (value) => call('set_language', { value }),
  useLanguage: (code, words) => call('use_language', { code, words }),
  setLook: (value) => call('set_look', { value }),
  windowControl: (action) => call('window_control', { action }),
  updateState: () => call('update_state'),
  lookForUpdate: () => call('look_for_update'),
  installUpdate: (version) => call('install_update', { version }),
  setLookForUpdates: (value) => call('set_look_for_updates', { value }),
  setNotifyWhenHidden: (value) => call('set_notify_when_hidden', { value }),
  setMode: (mode) => call('set_mode', { mode }),
  takeOpenDefaults: () => call('take_open_defaults'),
  dismissOpenOffer: () => call('dismiss_open_offer'),
  dismissFirstSetup: () => call('dismiss_first_setup'),
  stopAll: () => call('stop_all'),
  openPort: (port) => call('open_port', { port }),
  taskTodo: (task) => call('task_todo', { task }),
  detectPrograms: () => call('detect_programs'),
  quitApp: (confirmed) => call('quit_app', { confirmed: confirmed ?? false }),
  setCommands: (path, on) => call('set_commands', { path, on }),
  processes: () => call('processes'),
  processOutput: (id, from, max) => call('process_output', { id, from, max }),
  stopProcess: (id) => call('stop_process', { id }),
  restartProcess: (id) => call('restart_process', { id }),
  tellAboutProcess: (id, note) => call('tell_about_process', { id, note }),
  moreTime: (id, secs) => call('more_time', { id, secs }),
  toBackground: (id) => call('to_background', { id }),
  setProcessLimit: (id, secs) => call('set_process_limit', { id, secs }),
  setProcessSettings: (settings) => call('set_process_settings', { settings }),
  clearProcessLogs: () => call('clear_process_logs'),
  openProcessLog: (task, step) => call('open_process_log', { task, step }),
  openProjectPage: () => call('open_project_page'),
  openNewestRelease: () => call('open_newest_release'),
  openExtensionFolder: () => call('open_extension_folder'),
  mcpConfig: () => call('mcp_config'),
  setMcpConfig: (config) => call('set_mcp_config', { config }),
  mcpServers: () => call('mcp_servers'),
  reconnectMcpServer: (name) => call('reconnect_mcp_server', { name }),
  prepareSignIn: (name) => call('prepare_sign_in', { name }),
  startSignIn: (name, clientId, clientSecret, acceptApart) =>
    call('start_sign_in', { name, client_id: clientId, client_secret: clientSecret, accept_apart: acceptApart }),
  cancelSignIn: (name) => call('cancel_sign_in', { name }),
  signOutServer: (name) => call('sign_out_server', { name }),
  setAttachmentSettings: (settings) => call('set_attachment_settings', { settings }),
  webSettings: () => call('web_settings'),
  setWebSettings: (settings) => call('set_web_settings', { settings }),
  setSafetySettings: (settings) => call('set_safety_settings', { settings }),
  setExtraTools: (settings) => call('set_extra_tools', { settings }),
  captureWindows: () => call('capture_windows'),
  chooseWindow: (task, callId, window) => call('choose_window', { task, call_id: callId, window }),
  setControlSettings: (settings) => call('set_control_settings', { settings }),
  toolServer: () => call('tool_server'),
  setToolServer: (on) => call('set_tool_server', { on }),
  newToolServerPort: () => call('new_tool_server_port'),
  toolServerToken: () => call('tool_server_token'),
  newToolServerToken: () => call('new_tool_server_token'),
  disconnectProgram: (id) => call('disconnect_program', { id }),
  selfCheck: () => call('self_check'),
  probeChat: (tab) => call('probe_chat', { tab }),
  setWorkstyleSettings: (settings) => call('set_workstyle_settings', { settings }),
  myCommands: () => call('my_commands'),
  roles: () => call('roles'),
  setRoles: (roles) => call('set_roles', { roles }),
  setChatRole: (chat, role) => call('set_chat_role', { chat, role }),
  setMyCommands: (commands) => call('set_my_commands', { commands }),
  hooks: () => call('hooks'),
  setHooks: (hooks) => call('set_hooks', { hooks }),
  prompts: () => call('prompts'),
  setPrompts: (prompts) => call('set_prompts', { prompts }),
  unattended: () => call('unattended'),
  saveSchedule: (draft) => call('save_schedule', { draft }),
  removeSchedule: (id) => call('remove_schedule', { id }),
  pauseSchedule: (id, paused) => call('pause_schedule', { id, paused }),
  runScheduleNow: (id) => call('run_schedule_now', { id }),
  setAwayUpdates: (chat, on) => call('set_away_updates', { chat, on }),
  setMayAsk: (chat, on) => call('set_may_ask', { chat, on }),
  setTakesWork: (chat, on) => call('set_takes_work', { chat, on }),
  skills: () => call('skills'),
  openSkillsFolder: () => call('open_skills_folder'),
  openSkillFolder: (folder) => call('open_skill_folder', { folder }),
  userInstructions: () => call('user_instructions'),
  setUserInstructions: (text) => call('set_user_instructions', { text }),
  openUserInstructions: () => call('open_user_instructions'),
  instructionUses: () => call('instruction_uses'),
  chatAccess: () => call('chat_access'),
  pendingPlans: () => call('pending_plans'),
  siteSizes: () => call('site_sizes'),
  setDefaultAccess: (level) => call('set_default_access', { level }),
  setChatAccess: (chat, level) => call('set_chat_access', { chat, level }),
  setChatTools: (chat, group, on) => call('set_chat_tools', { chat, group, on }),
  setPlanMode: (chat, on) => call('set_plan_mode', { chat, on }),
  answerPlan: (chat, seq, approve, note) => call('answer_plan', { chat, seq, approve, note }),
  setSiteResultChars: (site, chars) => call('set_site_result_chars', { site, chars }),
  sitesOverview: () => call('sites_overview'),
  openSite: (site) => call('open_site', { site }),
  commandRules: () => call('command_rules'),
  addCommandRule: (draft) => call('add_command_rule', { draft }),
  removeCommandRule: (id) => call('remove_command_rule', { id }),
  allowCommandAlways: (task, callId, preview, anyArgs) =>
    call('allow_command_always', { task, call_id: callId, preview, any_args: anyArgs }),
};
