// What the Rust side sends, mirrored from src-tauri/src/model.rs and the
// engine's own types (galamay-engine, galamay-node, galamay-protocol wire).
// Every string in here may come from an AI's output or from a file name:
// render it as text only.

export type Access = 'read' | 'read_write';
export type Remember = 'once' | 'task';
export type Risk = 'write' | 'delete' | 'overwrite' | 'run' | 'external';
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
  | 'delete'
  | 'run'
  | 'call';

/**
 * Which chat something belongs to (protocol wire ChatLabel). The site's name
 * comes from the extension and the title from a web page: both are untrusted
 * text.
 */
export interface ChatLabel {
  /** The chat's id; empty when the engine does not know the chat. */
  chat: string;
  /** The site's id, such as `chatgpt`. */
  site?: string | null;
  /** The site's name as people know it, such as `ChatGPT`. */
  site_name?: string | null;
  /** The chat's title when this was recorded. */
  title?: string | null;
  /** The chosen model's name as the page showed it, where Galamay can read it. */
  model?: string | null;
}

/** The browser the paired extension runs in, as the extension says. */
export interface ClientInfo {
  browser: string;
  browser_version?: string | null;
  platform?: string | null;
}

/** What is known of the paired extension (galamay-engine PairingDetails). */
export interface PairingDetails {
  origin: string;
  /** The name the user gave this pairing, at most 40 characters. */
  name?: string | null;
  client?: ClientInfo | null;
  ext_version?: string | null;
  /** Milliseconds since 1970; 0 for a pairing made before this was recorded. */
  paired_at: number;
  /** Milliseconds since 1970. */
  last_connected_at?: number | null;
}

/** One item of the AI's task list; `status` is `todo`, `doing` or `done`. */
export interface TodoItem {
  text: string;
  status: string;
}

/** The AI's task list of one chat (galamay-engine TodoList). */
export interface TodoList {
  chat: ChatLabel;
  /** The task that wrote it last, when the engine knows. */
  task?: string | null;
  items: TodoItem[];
}

/** One instruction file that went into a chat's start (galamay-engine InstructionFile). */
export interface InstructionFile {
  /** The file, with `/` between names. */
  path: string;
  /** Whether it is the user-wide file in Galamay's own folder. */
  user_wide: boolean;
  /** How many characters of it were given. */
  chars: number;
  /** It is longer than what was left of the limit. */
  cut: boolean;
  /** How many values that look like secrets were masked in it. */
  masked: number;
}

/** What one chat was given at its start from instruction files and skills (galamay-engine ChatInstructions). */
export interface ChatInstructions {
  chat: ChatLabel;
  files: InstructionFile[];
  /** Files found and not used, and why. */
  skipped: string[];
  /** How many skills were listed. */
  skills: number;
}

/** The settings for instruction files and skills. */
export interface WorkStyleSettings {
  project_instructions: boolean;
  /** The names of the skills the user switched off. */
  disabled_skills: string[];
}

/** One prompt of the user's library (galamay-protocol SavedPrompt). */
export interface SavedPrompt {
  name: string;
  text: string;
}

/** A role the user can give a chat (galamay-engine Role). */
export interface Role {
  name: string;
  /** What the AI is told in a chat with this role. */
  words: string;
  access: AccessLevel;
  /** The groups of tools that are off. */
  off: ToolGroup[];
}

/** One of the user's own commands (galamay-engine SavedCommand). */
export interface SavedCommand {
  name: string;
  description: string;
  program: string;
  args: string[];
  cwd: string;
}

/** When a hook runs (galamay-engine HookWhen). */
export type HookWhen = 'before' | 'after';

/** One of the user's hooks (galamay-engine SavedHook). */
export interface SavedHook {
  name: string;
  when: HookWhen;
  /** Tool names, or a start with a star at the end. */
  tools: string[];
  /** Only calls in this granted folder; null for all. */
  folder: string | null;
  program: string;
  args: string[];
  timeout_secs: number;
  enabled: boolean;
}

/** The user's hooks, and the file of a list that could not be read. */
export interface HookList {
  hooks: SavedHook[];
  /** While set, the calls a hook may be for are all refused. */
  lost: string | null;
}

/** One skill folder (galamay-engine SkillInfo). */
export interface SkillInfo {
  name: string;
  /** The one line about it; empty for a broken skill. */
  description: string;
  /** In Galamay's own folder (`user`) or in a granted folder (`project`). */
  source: 'user' | 'project';
  folder: string;
  enabled: boolean;
  /** Why it cannot be used. */
  problem?: string | null;
  /** The skill itself is broken, not only replaced by another of the same name. */
  broken: boolean;
}

/** One of the AI's watches on a file or folder (galamay-engine WatchInfo). */
export interface WatchInfo {
  id: string;
  chat: ChatLabel;
  path: string;
  recursive: boolean;
  entries: number;
  waiting: number;
  age_secs: number;
  ends_in_secs: number;
}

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
  /** What the call writes, for a call that writes or edits a text file. */
  content?: ContentPreview;
  /** The command, for a call whose risk is `run`, and only then. */
  command?: CommandPreview;
  /** The server call, for a call whose risk is `external`, and only then. */
  external?: ExternalPreview;
  /** What only this app shows of a clipboard or screen call: the text or the picture. */
  extra?: ExtraPreview;
}

/** What a clipboard or screen call shows beyond text (protocol section 3, `extra`). */
export interface ExtraPreview {
  kind: 'clipboard_read' | 'clipboard_write' | 'screen';
  /** The clipboard text a read will hand over, cut when long. */
  text?: string;
  /** The full length of the text, in characters. */
  text_chars?: number;
  text_complete: boolean;
  /** A small copy of the picture that will be sent. */
  image?: ImagePreview;
  /** The user picks the window in this app; the call cannot be allowed before. */
  choose_window: boolean;
}

export interface ImagePreview {
  mime: string;
  /** PNG bytes, base64. */
  data: string;
  /** Pixel size of the picture that will be sent. */
  width: number;
  height: number;
  /** Size of that picture in bytes. */
  bytes: number;
  what: string;
}

/** A window the user can pick for a screenshot. */
export interface WindowChoice {
  id: number;
  title: string;
  app: string;
}

/** The optional tool groups; each is off until the user turns it on. */
export interface ExtraTools {
  sys_info: boolean;
  sqlite: boolean;
  clipboard: boolean;
  screen: boolean;
}

/** A call of a connected server's tool (protocol section 3). */
export interface ExternalPreview {
  server: string;
  tool: string;
  /** The arguments as indented JSON, cut with a closing line when longer than the limit. */
  arguments: string;
  complete: boolean;
  /** What the server says of the tool; a server can be wrong. */
  read_only: boolean;
  destructive: boolean;
}

/** How Galamay reaches a tool server. */
export type Transport =
  | { kind: 'stdio'; program: string; args: string[]; cwd?: string | null; env: Record<string, string> }
  | { kind: 'http'; url: string; headers: Record<string, string> }
  | { kind: 'websocket'; url: string; headers: Record<string, string> };

export interface ToolSetting {
  enabled: boolean;
  /** Whether a call runs without asking. */
  allow: boolean;
}

/** What the user decided for a whole tool server: its tools run without asking in Auto mode, ask, or are not offered. */
export type ServerRule = 'allow' | 'ask' | 'block';

export interface ServerConfig {
  /** 1 to 24 of `a-z 0-9 _ -`, starting with a letter. */
  name: string;
  enabled: boolean;
  transport: Transport;
  tools: Record<string, ToolSetting>;
  call_secs: number;
  rule: ServerRule;
}

export interface McpConfig {
  servers: ServerConfig[];
}

export interface ServerTool {
  name: string;
  call_name: string;
  /** The server's own words. */
  description: string;
  signature: string;
  enabled: boolean;
  allow: boolean;
  read_only: boolean;
  /** It may destroy something: it does not only read, and the server did not say it destroys nothing. */
  destructive: boolean;
  /** The server itself says it may destroy something; only this is told as its words. */
  says_destructive: boolean;
}

/** How the sign-in to a tool server stands. It never holds a token. */
export interface SignInView {
  state: 'not_needed' | 'needed' | 'waiting' | 'signed_in' | 'failed';
  /** A sign-in is kept, so there is something to sign out of. */
  stored: boolean;
  host: string;
  scopes: string[];
  error?: string;
}

/** What is shown before the browser opens for a sign-in. */
/** A host of a sign-in that is not the one the browser opens. */
export interface PlanHost {
  role: 'issuer' | 'tokens' | 'registration' | 'sign_out';
  host: string;
}

export interface SignInPlan {
  host: string;
  other_hosts: PlanHost[];
  /** Hosts apart from the page's: the sign-in needs the user's yes to them. */
  apart: string[];
  /** What the access is valid for, when that is more than this server. */
  resource_wider: string | null;
  server_host: string;
  other_host: boolean;
  /** The service registers Galamay by itself; otherwise a client ID is typed. */
  registers: boolean;
  client_id: string;
  redirect_address: string;
  scopes: string[];
}

export interface ServerStatus {
  name: string;
  enabled: boolean;
  state: 'off' | 'connecting' | 'ready' | 'failed' | 'blocked' | 'sign_in';
  sign_in: SignInView;
  rule: ServerRule;
  error?: string;
  server_name: string;
  server_version: string;
  tools: ServerTool[];
  skipped: string[];
}

export interface AttachmentSettings {
  long_results_as_file: boolean;
  ai_attachments: boolean;
}

/** What the user allows the web tools (`web.fetch`, `web.search`, `http.request`). */
export interface WebSettings {
  enabled: boolean;
  /** Lets a call reach this computer or the local network; such a call asks every time. */
  allow_local: boolean;
  /** Hosts whose reads run without asking in Auto mode. */
  read_hosts: string[];
  /** Hosts whose reads and changes run without asking in Auto mode. */
  write_hosts: string[];
  /** Where `web.search` looks. */
  search_source: 'duckduckgo' | 'searxng';
  /** The address of the user's SearXNG instance; empty when there is none. */
  searxng_url: string;
}

/** Whether values that look like secrets are masked in what is typed into a chat. */
export interface SafetySettings {
  mask_secrets: boolean;
  /** Whether the notes of the granted folders go to the AI once, at the start of a new chat. */
  notes_in_new_chats: boolean;
  /** Whether a task that runs is paused when the chosen model changes. */
  pause_on_model_change: boolean;
}

/** Where the control server is and the token a program needs for it. The token is a secret. */
export interface ControlEndpoint {
  url: string;
  token: string;
}

/** What the user chose for the control server; sending is never on while the server is off. */
export interface ControlSettings {
  enabled: boolean;
  allow_send: boolean;
  /** "Let agents switch Gemini between Chat and Task": on by default. A change of the site's page, never of a Galamay permission. */
  allow_mode_switch: boolean;
}

/** The control server's settings with, while it runs, where it is. */
export interface ControlStatus extends ControlSettings {
  endpoint: ControlEndpoint | null;
}

/** A program connected to the tool server. */
export interface ConnectedProgram {
  /** Its chat id, as `chat_access` lists it. */
  id: string;
  /** How it is named: "Another program", and what it calls itself. */
  chat: ChatLabel;
  /** Milliseconds since 1970. */
  connected_at: number;
  last_used_at: number;
  task: string | null;
}

/** The tool server for other programs. Its token is asked for only when it is shown or copied. */
export interface ToolServerView {
  enabled: boolean;
  /** Where it is, while it runs. */
  url: string | null;
  /** Why it does not run although it is on. */
  problem: string | null;
  /** The kept port is in use by something else. */
  port_taken: boolean;
  programs: ConnectedProgram[];
}

/** The state a chat page reports (protocol section 3, `chat_ready`). */
export type PageState = 'ready' | 'busy' | 'signed_out' | 'message_cap' | 'captcha' | 'needs_user' | 'error';

/** The mode of a site that has two (Gemini: Chat and Task). */
export type SiteMode = 'chat' | 'task';

/** A site the extension supports. The address is not here: the window asks for a site by its id. */
export interface SiteView {
  id: string;
  name: string;
}

/** A chat tab the extension reported (galamay-engine ChatView). No message text is in it. */
export interface ChatView {
  tab: number;
  chat: ChatLabel;
  state: PageState;
  /** The tab is reported on the extension's session now. */
  present: boolean;
  /** The tab is in the background. */
  hidden: boolean;
  mode?: SiteMode;
  task_live: boolean;
}

/** What the Sites screen shows: the sites the extension listed, the chat tabs, and the newest site check of each tab. */
export interface SitesView {
  sites: SiteView[];
  chats: ChatView[];
  probes: ProbeReport[];
}

/** What a site check looked for on a chat page. */
export type ProbeName = 'composer' | 'send_button' | 'stop_button' | 'user_message' | 'assistant_message' | 'chat_id';

/** What the extension found on a chat page when Galamay asked (galamay-engine ProbeReport). No page text is in it. */
export interface ProbeReport {
  tab: number;
  /** The site's id, such as `chatgpt`. */
  provider: string;
  /** The extension's verdict: whether the page looks the way the site's adapter expects. */
  ok: boolean;
  checks: { name: ProbeName; found: number }[];
  busy: boolean;
  composer_chars: number;
  took_ms: number;
  /** When the answer arrived, in milliseconds since 1970. */
  at_ms: number;
}

/** What one line of a content preview is. */
export type LineOp = 'same' | 'add' | 'del' | 'gap';

export interface ContentLine {
  op: LineOp;
  /** Its number in the file as it is now; absent for an added line and a gap. */
  old?: number;
  /** Its number in the file as it will be; absent for a removed line and a gap. */
  new?: number;
  /** The line, escaped by the engine; a gap's text says how many lines are left out. */
  text: string;
}

/** The start of a new file, or the changed lines of a file (protocol section 3). */
export interface ContentPreview {
  kind: 'new' | 'diff' | 'summary';
  lines: ContentLine[];
  added: number;
  removed: number;
  /** False when lines were left out or cut. */
  complete: boolean;
}

/** The command a call runs, or the text it types into one (protocol section 3). */
export interface CommandPreview {
  program: string;
  args: string[];
  /** The exact command line Windows passes to the program. */
  line: string;
  background: boolean;
  wait_secs: number;
  /** What happens to a foreground command when the wait is over. */
  at_limit: 'background' | 'stop';
  /** When a background command is stopped at the latest, in seconds after its start. */
  limit_secs?: number;
  /** How risky the command is, by its program and arguments. */
  class?: CommandClass;
  /** What made it that class, in a few plain words. */
  class_why?: string;
  /** For `proc.write`: the running process the text in `line` goes to. */
  input?: string;
  /** For `proc.shell`: the terminal the line runs in. */
  terminal?: string;
}

/** How risky a command is (galamay-protocol CommandClass). */
export type CommandClass = 'safe' | 'caution' | 'dangerous';

/** One of the AI's processes (galamay-engine ProcessInfo). */
/** A TCP port a process listens on. */
export interface ListenPort {
  port: number;
  /** The address it listens on, such as 127.0.0.1. */
  address: string;
  /** The Windows process id of the program that listens. */
  pid: number;
  /** That program's file name. */
  name: string;
}

export interface ProcessInfo {
  /** `p3`; empty for a process of an earlier run of Galamay. */
  id: string;
  chat: string;
  /** That chat's site and title when the process started; only `chat`, empty, for an earlier run's. */
  chat_label?: ChatLabel | null;
  tab: number | null;
  task: string;
  step: number;
  card_id: string;
  program: string;
  args: string[];
  line: string;
  cwd: string;
  background: boolean;
  running: boolean;
  /** Its state in plain words. */
  state: string;
  /** How it ended; absent while it runs, and for an earlier run's that may still run. */
  ended?: 'ok' | 'failed' | 'stopped' | null;
  exit_code: number | null;
  /** Milliseconds since 1970. */
  started_at: number;
  running_ms: number;
  last_output_ms_ago: number | null;
  limit_left_ms: number | null;
  /** `ai`, `user`, `limit` or `galamay`. */
  stopped_by: string | null;
  output_lines: number;
  output_bytes: number;
  log: string | null;
  log_problem: string | null;
  pid: number | null;
  /** The TCP ports it, or what it started, listens on; set when the processes are listed. */
  ports?: ListenPort[];
  /** How many times it was restarted. */
  restarts?: number;
  /** Whether it can be restarted: it runs, or ran, in the background. */
  can_restart?: boolean;
  /** Whether its input is open, so the AI can type into it. */
  takes_input?: boolean;
  detached: boolean;
  earlier: boolean;
}

/** Lines of a process's output; each `<n> <o|e> <seconds>| <text>`. */
export interface OutputPage {
  from: number;
  to: number;
  lines: string[];
  total: number;
  gap: string | null;
}

export interface ProcessSettings {
  on_quit: 'stop' | 'leave_running';
  local_time: 'while_commands_on' | 'off';
  log_retention: 'seven_days' | 'forever';
  max_wait_secs: number;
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
  /** For each of `calls`, what the approval may offer to remember in the Auto allow-list. */
  offers?: RuleOffers[];
  /** For each of `calls`, whether it needs an answer every time, so that it cannot be allowed for the task. */
  every_time?: boolean[];
  /** For each of `calls`, how many later changes of the reply do not run when it is denied, unlisted ones included. */
  later?: number[];
  /** What the user wrote last in that chat, when it is not the request that started the task. */
  asked?: string | null;
  /** The chat it came from. */
  chat?: ChatLabel | null;
  /** What tools may run in that chat now; a call above it is refused whatever is decided. */
  access?: AccessLevel;
  /** Plan mode is on in that chat. */
  plan?: boolean;
  /** The other chat whose question these calls answer. */
  asked_by?: string | null;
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

/** Pairing is locked after several wrong codes; seconds left when the status was read. */
export interface PairingLock {
  remaining_secs: number;
}

/** Chrome, Edge, Brave and the like cannot be told apart by their extension's origin. */
export type BrowserFamily = 'chromium' | 'firefox';

export interface StatusView {
  port: number;
  connected: boolean;
  ext_version: string | null;
  paired_origin: string | null;
  /** What is known of the paired extension, when paired. */
  paired?: PairingDetails | null;
  /** The kind of browser whose extension was refused a moment ago because another one is paired. */
  other_browser?: BrowserFamily | null;
  pairing: PairingView | null;
  /** The pairing lock after several wrong codes, while there is one. */
  pairing_lock?: PairingLock | null;
  open_tasks: number;
  mode: ApprovalMode;
  /** The level of a chat that has none of its own. */
  default_access?: AccessLevel;
  /** How many chats are in plan mode. */
  plans_on?: number;
}

/** What tools may run in a chat (protocol section 7, "Access level per chat"). */
export type AccessLevel = 'read_only' | 'read_write' | 'full';

/** One line of the self-check (src-tauri/src/selfcheck.rs). */
export interface CheckLine {
  check: 'storage' | 'extension' | 'folders' | 'page';
  state: 'ok' | 'todo' | 'problem';
  detail: string;
}

/** A group of tools that can be off in a chat (galamay-protocol ToolGroup). */
export type ToolGroup = 'commands' | 'git' | 'web' | 'servers' | 'computer' | 'databases';

/** One chat with a tab, or with a level or plan switch of its own. */
export interface ChatAccess {
  chat: ChatLabel;
  /** The level in force when plan mode is off. */
  access: AccessLevel;
  /** The user chose this level for the chat; else it follows the default. */
  own: boolean;
  /** Plan mode is on: only tools that read run. */
  plan: boolean;
  /** The groups of tools that are off in this chat. */
  off?: ToolGroup[];
  /** The name of the role the user gave this chat. */
  role?: string | null;
  /** Another chat asked this one for work: the level that holds until the user writes in it. */
  asked?: AccessLevel | null;
  /** A chat tab shows this chat now. */
  open: boolean;
}

/** A plan the AI sent that waits for the user's answer. */
export interface PendingPlan {
  chat: ChatLabel;
  seq: number;
  text: string;
  /** When it was sent, in milliseconds since 1970. */
  at: number;
}

/** The size of a result for one site (protocol section 5, "Result size per site"). */
export interface SiteSize {
  site: string;
  name: string;
  result_chars: number;
  default_chars: number;
  changed: boolean;
  min_chars: number;
  max_chars: number;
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
  /** Whether the AI may run commands in it. */
  commands: boolean;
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
  /** The chat it came from, when the engine knows. */
  chat?: ChatLabel | null;
  /** The chat's browser tab, when the engine knows. */
  tab?: number | null;
  /** What Galamay is doing for it now, while it is open. */
  activity?: Activity | null;
  /** How far the AI's own task list of this task is, when it wrote one. */
  todo?: TodoCount | null;
  /** How many of its steps can still be undone. */
  undoable?: number;
}

export interface TodoCount {
  done: number;
  total: number;
}

/** What Galamay is doing for a task now (protocol section 3, `Activity`). */
export type ActivityKind =
  | 'planning'
  | 'waiting_approval'
  | 'running'
  | 'typing_results'
  | 'waiting_for_chat'
  | 'waiting_for_ai'
  | 'paused'
  | 'ended'
  | (string & {});

export interface Activity {
  kind: ActivityKind;
  /** In plain words, such as "Running call 2 of 3: Render the scene"; a paused text says why and what to do. */
  text: string;
  /** Why it waits, besides its kind: `tab_hidden` is a chat whose tab is in the background. A reason this version does not know is ignored. */
  why?: 'tab_hidden' | (string & {});
}

export type CardStatus = 'waiting' | 'needs_approval' | 'running' | 'done' | 'failed' | 'blocked' | 'denied' | 'skipped' | 'undone';

/** Progress a tool server reported for a running call; its message is the server's words. */
export interface CardProgress {
  done: number;
  total?: number | null;
  message?: string | null;
}

/**
 * A card of a call, as the side panel shows it (protocol section 3). Only
 * what the window uses is listed.
 */
export interface Card {
  /** `<task>:<step>:<call id>`. */
  id: string;
  call_id: string;
  tool?: string;
  status?: CardStatus;
  /** When the call started running, in milliseconds since 1970. */
  started_at?: number | null;
  /** When Galamay stops waiting for it at the latest, in milliseconds since 1970. */
  ends_at?: number | null;
  progress?: CardProgress | null;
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
  | { by: 'mode'; mode: string }
  | { by: 'rule'; rule: string; text: string };

/** Which arguments a rule of the Auto allow-list lets through. */
export type RuleScope = 'exact' | 'prefix' | 'any';

/** One rule of the Auto allow-list (galamay-node CommandRule). */
export interface CommandRule {
  id: string;
  /** A program name, or the full path of one, in lower case. */
  program: string;
  scope: RuleScope;
  args: string[];
  /** Seconds since 1970. */
  added_at: number;
}

/** What the user writes to add a rule. */
export interface RuleDraft {
  program: string;
  scope: RuleScope;
  args: string[];
}

/** What an approval of a command may offer to remember. */
export interface RuleOffers {
  exact: boolean;
  any: boolean;
}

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
  /** For a command: how risky it was judged to be. */
  class?: CommandClass | null;
  /** The chat the change came from, with its title at the time. */
  chat?: ChatLabel | null;
}

export interface UndoFailure {
  step: number;
  path: string;
  reason: string;
  /** What a command or another program did: it stays, and is no failure. */
  kept?: boolean;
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

/** How the window looks: how much moves, the size of the text, the colours and the room between things. */
/** What the tray and the notifications say in the window's language (`notify.rs`). */
export interface NativeWords {
  open: string;
  quit: string;
  waiting: string[];
  tip: string[];
  running: string[];
  modes: Record<string, string>;
  process: string;
  schedule: string;
  /** The tray's entry that stops every task and every program of the AI. */
  stop_all: string;
  /** Said once, the first time the window closes into the tray. */
  still_here: string;
  /** The tray's line while the AI works. */
  working: string;
  /** The notification that a long task ended. */
  finished: string;
  /** The notification that a long task failed. */
  stopped_early: string;
  /** The notification that a task paused. */
  paused: string;
}

export interface Look {
  style: 'lively' | 'still' | 'simple';
  text: 'medium' | 'large' | 'larger';
  theme: 'system' | 'light' | 'dark';
  spacing: 'roomy' | 'compact';
}

/** What the window's own title bar asks of Windows. */
export type WindowAction = 'minimize' | 'maximize' | 'close' | 'drag';

/** Where an update of Galamay stands. */
export type UpdateView =
  | { state: 'not_set_up' }
  | { state: 'not_looked' }
  | { state: 'looking' }
  | { state: 'newest' }
  | { state: 'available'; version: string; notes: string; by_hand: boolean }
  | { state: 'downloading'; version: string; percent: number | null }
  | { state: 'installing'; version: string }
  | { state: 'failed'; message: string };

/** What a new copy set up by itself when its first browser paired. */
export interface FirstSetup {
  /** The folder it made and granted. */
  folder: string | null;
  /** Whether it starts with the computer now, hidden in the tray. */
  starts_with_computer: boolean;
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
  look: Look;
  look_for_updates: boolean;
  /** A copy set up before 0.5 still asks: offer once to let it work without asking. */
  open_offer: boolean;
  /** Null on a copy used before, and once seen. */
  first_setup: FirstSetup | null;
  path_style: PathStyle;
  /** The folder a browser loads the extension from; null in a build that carries none. */
  extension_folder: string | null;
  /** Why that folder could not be written, when it could not. */
  extension_problem: string | null;
  processes: ProcessInfo[];
  process_settings: ProcessSettings | null;
  attachment_settings: AttachmentSettings | null;
  safety_settings: SafetySettings | null;
  /** The rules of the Auto allow-list. */
  command_rules?: CommandRule[];
  /** The optional tool groups, while the engine runs. */
  extra_tools?: ExtraTools | null;
  /** The control server, while the engine runs; its token is in it while it is on. */
  control: ControlStatus | null;
  /** The tool server for other programs, while the engine runs. */
  tool_server?: ToolServerView | null;
  /** The newest site check of each chat of the history that has one. */
  probes: ProbeReport[];
  /** The AI's task list of each chat, the one written last first. */
  todo_lists?: TodoList[];
  /** What each chat was given at its start from instruction files and skills, the newest chat first. */
  instruction_uses?: ChatInstructions[];
  /** The settings for instruction files and skills, while the engine runs. */
  workstyle_settings?: WorkStyleSettings | null;
  /** The AI's running watches on files and folders, the newest first. */
  watches?: WatchInfo[];
  /** The cards of the calls running now, by task: what a window that opens or reloads while calls run starts from. */
  running_calls?: Record<string, Card[]>;
  /** The chats and what may run in each, while the engine runs. */
  chat_access?: ChatAccess[];
  /** Plans that wait for the user's answer. */
  pending_plans?: PendingPlan[];
  /** The size of a result for each site, while the engine runs. */
  site_sizes?: SiteSize[];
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
export type PairingClosedCause = 'paired' | 'unfinished' | 'attempts' | 'expired' | 'replaced' | 'cancelled' | 'error' | 'locked' | (string & {});

/** How a pairing code ended, as the engine reported it. */
export interface PairingClosed {
  cause: PairingClosedCause;
  /** The engine's own words. */
  reason: string;
}

/** When a scheduled message goes, in the computer's local time (protocol section 12). */
export type When =
  /** `at` is `YYYY-MM-DDTHH:MM`. */
  | { kind: 'once'; at: string }
  /** `days` are 1 (Monday) to 7 (Sunday); `time` is `HH:MM`. */
  | { kind: 'days'; days: number[]; time: string }
  | { kind: 'hours'; hours: number };

/** A scheduled message as it is saved. Exactly one of `text` and `prompt`. */
export interface ScheduleDraft {
  id: string | null;
  name: string;
  text: string | null;
  prompt: string | null;
  site: string;
  chat: string;
  when: When;
}

export interface LastRun {
  /** Milliseconds since 1970. */
  at: number;
  result: 'sent' | 'missed' | 'failed';
  why?: string | null;
}

export interface ScheduleInfo {
  id: string;
  name: string;
  text?: string | null;
  prompt?: string | null;
  chat: ChatLabel;
  /** A chat tab shows the chat now. */
  chat_open: boolean;
  when: When;
  paused: boolean;
  failures: number;
  /** Milliseconds since 1970. */
  next?: number | null;
  /** Why a message that is due has not gone yet. */
  waiting?: string | null;
  last?: LastRun | null;
}

/** A chat whose ended processes the AI is told of. */
export interface AwayChat {
  chat: string;
  /** It has had its five updates in a row and waits for the user. */
  resting: boolean;
}

export interface Unattended {
  schedules: ScheduleInfo[];
  away: AwayChat[];
  /** A schedule has been saved before. */
  told: boolean;
  /** The extension connected cannot take messages Galamay sends by itself. */
  update_extension: boolean;
  /** The chats that may ask other chats or take work from them. */
  helpers: HelpChat[];
  /** A chat has been let take work before. */
  takes_told: boolean;
}

/** A chat with one of the two switches for work between chats on. */
export interface HelpChat {
  chat: string;
  /** The short name Galamay made for it, such as chat-1. */
  name: string;
  may_ask: boolean;
  takes: boolean;
}

/** An engine event, as the engine serializes it (tagged by `event`). */
export type EngineEvent =
  | { event: 'listening'; port: number }
  | { event: 'recovered'; report: RecoveryReport }
  | { event: 'connection'; connected: boolean; ext_version?: string }
  | { event: 'other_browser'; browser: BrowserFamily }
  | { event: 'pairing_opened'; expires_in_secs: number }
  | { event: 'pairing_closed'; reason: string; cause: PairingClosedCause }
  | { event: 'pairing_locked'; remaining_secs: number }
  | { event: 'pairing_unlocked' }
  | { event: 'paired'; origin: string }
  | { event: 'unpaired' }
  | { event: 'task'; task: string; tab: number; state: TaskState; reason?: string; goal: string; chat?: ChatLabel }
  | { event: 'activity'; task: string; tab: number; activity: Activity }
  | { event: 'cards'; task: string; tab: number; cards: Card[] }
  | { event: 'approval_pending'; task: string; tab: number; calls: CallPreview[]; chat?: ChatLabel; access?: AccessLevel; plan?: boolean }
  | { event: 'access_changed'; chat: string; access: AccessLevel; plan: boolean }
  | { event: 'default_access_changed'; access: AccessLevel }
  | { event: 'plan_submitted'; chat: ChatLabel; seq: number; text: string }
  | { event: 'plan_closed'; chat: string; seq: number; approved: boolean }
  | { event: 'approval_closed'; task: string }
  | { event: 'undo_report'; task: string; restored: number; failed: UndoFailure[] }
  | { event: 'reply_ignored'; tab: number; turn: number; reason: string }
  | { event: 'reply_too_large'; tab: number; turn: number; chars: number; limit: number }
  | { event: 'mode_changed'; mode: ApprovalMode; previous: ApprovalMode; by: 'app' | 'extension' }
  | { event: 'process_started'; info: ProcessInfo }
  | { event: 'process_changed'; info: ProcessInfo }
  | { event: 'process_output'; id: string; lines: number }
  | { event: 'process_notice'; id: string; what: string }
  | { event: 'servers_changed' }
  | { event: 'chats_changed' }
  | { event: 'programs_changed' }
  | { event: 'probe_report'; report: ProbeReport }
  | { event: 'unattended_changed' }
  | { event: 'unattended_notice'; what: string }
  | { event: 'warning'; message: string };

export type UiEvent =
  | { kind: 'engine'; event: EngineEvent }
  | { kind: 'resync' }
  | { kind: 'engine_state'; engine: EngineView }
  | { kind: 'close_requested' }
  | { kind: 'show_approvals' }
  /** A notification about a process was clicked; `id` names it. */
  | { kind: 'show_processes'; id?: string }
  | { kind: 'show_schedules' }
  /** A notification that a task ended or paused was clicked. */
  | { kind: 'show_home' }
  /** The user dropped something on the window: its full path, not yet checked. */
  | { kind: 'dropped'; path: string }
  | { kind: 'quit_requested' }
  | { kind: 'update'; update: UpdateView };

export type ErrorCode = 'invalid' | 'engine_down' | 'changed' | 'busy' | 'refused' | 'failed';
