/**
 * Wire types for the local link, docs/protocol.md section 3 (protocol version 3).
 *
 * These types describe messages after validation. Nothing that arrives on the
 * socket may be used as one of these types before it has passed through
 * `parseEngineMessage` in `./validate.ts`.
 */

export const PROTOCOL_VERSION = 3 as const;

/** Section 2: default port and the nine fallbacks, tried in this order. */
export const LINK_PORTS: readonly number[] = Object.freeze([
  47615, 47616, 47617, 47618, 47619, 47620, 47621, 47622, 47623, 47624,
]);
export const LINK_PATH = '/link';
/** Section 2: one JSON object per text frame, at most 1 MiB. */
export const MAX_FRAME_BYTES = 1024 * 1024;
/** Section 2: the extension sends `ping` every 20 seconds. */
export const PING_INTERVAL_MS = 20_000;
/** Section 2: the engine drops a connection that has sent nothing for 60 seconds. */
export const ENGINE_IDLE_LIMIT_MS = 60_000;
/** Section 2: a pairing or session answer that takes longer than this counts as no answer. */
export const ANSWER_TIMEOUT_MS = 10_000;
/** Section 3, "Reply size": the longest reply sent with its text, in UTF-16 code units. */
export const REPLY_MAX_CHARS = 170_000;

/** Section 3, welcome: how the engine's system writes paths. For display only. */
export const PATH_STYLES = ['windows', 'posix'] as const;
export type PathStyle = (typeof PATH_STYLES)[number];

export const ADAPTER_STATES = [
  'ready',
  'busy',
  'signed_out',
  'message_cap',
  'captcha',
  'needs_user',
  'error',
] as const;
export type AdapterState = (typeof ADAPTER_STATES)[number];

export const TASK_STATES = ['running', 'waiting_approval', 'paused', 'done', 'stopped', 'failed'] as const;
export type TaskState = (typeof TASK_STATES)[number];

export const CARD_STATUSES = [
  'waiting',
  'needs_approval',
  'running',
  'done',
  'failed',
  'blocked',
  'denied',
  'skipped',
  'undone',
] as const;
export type CardStatus = (typeof CARD_STATUSES)[number];

export const DETAIL_KINDS = ['text', 'list', 'diff', 'error'] as const;
export type DetailKind = (typeof DETAIL_KINDS)[number];

/**
 * `run` is a command (`proc.run`, section 6, "Commands"): it always comes with the preview's `command`.
 * `external` is a tool of a server the user connected (section 6, "Connected servers"): it always comes with `external`.
 */
export const RISKS = ['write', 'delete', 'overwrite', 'run', 'external'] as const;
export type Risk = (typeof RISKS)[number];

/** Section 3: the form of a `chat` value. */
export const CHAT_ID_PATTERN = /^[A-Za-z0-9_-]{1,64}$/;

/**
 * The engine's approval mode (section 7, "Approval modes"), from the
 * strictest. Each mode lets through everything the one before it does.
 */
export const APPROVAL_MODES = ['manual', 'accept_edits', 'auto', 'bypass'] as const;
export type ApprovalMode = (typeof APPROVAL_MODES)[number];
/** The modes a card can name as having let its call go ahead without asking: never `manual`. */
export const ALLOWING_MODES = ['accept_edits', 'auto', 'bypass'] as const;
export type AllowingMode = (typeof ALLOWING_MODES)[number];

export const REMEMBER = ['once', 'task'] as const;
export type Remember = (typeof REMEMBER)[number];

export const ERROR_CODES = [
  'bad_version',
  'unknown_type',
  'bad_message',
  'not_paired',
  'unauthorized',
  'pairing_closed',
  'bad_code',
  'unknown_tab',
  'unknown_task',
  'preview_mismatch',
  'not_waiting',
  'busy',
  'internal',
  'turn_used',
  'mode_refused',
  'unknown_attachment',
] as const;
export type ErrorCode = (typeof ERROR_CODES)[number];

export interface CardDetail {
  kind: DetailKind;
  text?: string;
  items?: string[];
}

export interface Card {
  id: string;
  call_id: string;
  tool: string;
  summary: string;
  status: CardStatus;
  reversible: boolean;
  detail?: CardDetail;
  raw?: string;
  /**
   * The paths of the call's effects exactly as its approval preview shows
   * them, in the order of its effects (`from` before `to`): at most 8 of at
   * most 512 characters. Absent until the node has planned the call.
   */
  paths?: string[];
  /** Present when the call needed approval and the approval mode let it go ahead without asking; stays on the card. */
  allowed_by_mode?: AllowingMode;
  /**
   * On a `skipped` card: the `call_id` of the earlier call of the same batch
   * that did not succeed, which is why this one did not run. At most
   * CALL_ID_CHARS characters.
   */
  skipped_after?: string;
  /** While running: when the call started, and when it will be stopped at the latest (ms since 1970). */
  started_at?: number;
  ends_at?: number;
  /** While running: how far the call is, as its server reports it. */
  progress?: CardProgress;
}

export interface CardProgress {
  done: number;
  total?: number;
  /** At most PROGRESS_MESSAGE_CHARS characters. */
  message?: string;
}
export const PROGRESS_MESSAGE_CHARS = 200;

/** What a task is doing now, in the app's own words (at most ACTIVITY_CHARS characters). */
export const ENGINE_ACTIVITY_KINDS = ['planning', 'waiting_approval', 'running', 'typing_results', 'waiting_for_chat', 'waiting_for_ai', 'paused', 'ended'] as const;
export type EngineActivityKind = (typeof ENGINE_ACTIVITY_KINDS)[number];
/** Why an activity waits, besides its kind: `tab_hidden` is a chat whose tab is in the background (section 3, `task_state`). */
export const ACTIVITY_WHYS = ['tab_hidden'] as const;
export type ActivityWhy = (typeof ACTIVITY_WHYS)[number];
export interface TaskActivity {
  kind: EngineActivityKind;
  text: string;
  /** Absent when the engine gave none, or one this version does not know. */
  why?: ActivityWhy;
}
export const ACTIVITY_CHARS = 300;

/**
 * Section 3, "Frame size": the limits of what the engine sends, in
 * characters (Unicode scalar values). They are strict on receipt: a message
 * that breaks one is invalid as a whole.
 */
/** At most this many `Card.paths` entries, each at most `CARD_PATH_CHARS` characters. */
export const CARD_PATHS_MAX = 8;
export const CARD_PATH_CHARS = 512;
/** A card's or a preview's `summary`, and a preview's `reason`. */
export const SUMMARY_CHARS = 2048;
/** A message's `id` and `re`. */
export const ID_CHARS = 64;
/** A call id (section 4). */
export const CALL_ID_CHARS = 32;
/** A tool name (section 4). */
export const TOOL_CHARS = 64;
/** A card id: `<task>:<step>:<call id>`. */
export const CARD_ID_CHARS = 108;
/** A card's `raw`, and its `detail.text` and `detail.items` together. */
export const DETAIL_CHARS = 4000;
/** A card's `detail.items`, each at most `DETAIL_ITEM_CHARS` characters. */
export const DETAIL_ITEMS_MAX = 20;
export const DETAIL_ITEM_CHARS = 512;
/** A preview's effects: one per call, or one `overwrite` per file of an `fs.replace` or a multi-file `fs.edit` (section 3). */
export const PREVIEW_EFFECTS_MAX = 5;
/** Each path of a preview's effect, and each `contents.sample` entry. */
export const PREVIEW_PATH_CHARS = 512;
/** An `error` `cause` (with code `pairing_closed` only). */
export const CAUSE_CHARS = 32;
/**
 * A preview's texts together: `summary`, `reason`, each effect's `op` and paths, every `contents.sample` entry.
 * 2 * 2,048 + 5 * (16 + 512) + 20 * 512: the engine's `PLANNED_TEXT_MAX` and docs/protocol.md section 3.
 * The shared fixture limits/engine_messages.json holds both sides to its edge.
 */
export const PREVIEW_TEXT_CHARS = 16_976;
/** `send_text` `text` (section 5). */
export const SEND_TEXT_CHARS = 24_000;
/** `instructions` `text`. */
export const INSTRUCTIONS_CHARS = 100_000;
/** `instructions` `notes`. */
export const NOTES_CHARS = 8_000;
/** First line of `instructions` `notes`. */
export const NOTES_START = '[galamay notes]';
/** `task_state` `reason` and `error` `message`. */
export const NOTE_CHARS = 2000;
/** `undo_report`: listed failures, and each one's `path` and `reason`. */
export const UNDO_FAILURES_MAX = 100;
export const UNDO_PATH_CHARS = 512;
export const UNDO_REASON_CHARS = 500;

export const EFFECT_OPS = ['list', 'stat', 'read', 'mkdir', 'write', 'overwrite', 'copy', 'move', 'delete', 'run', 'call'] as const;
export type EffectOp = (typeof EFFECT_OPS)[number];
/** The operations that take a source and a target; every other one takes one path. */
export const TWO_PATH_OPS = ['copy', 'move'] as const;
export type TwoPathOp = (typeof TWO_PATH_OPS)[number];

/** One effect of a call: `copy` and `move` carry `from` and `to`, every other op carries `path`. */
export type Effect = { op: TwoPathOp; from: string; to: string } | { op: Exclude<EffectOp, TwoPathOp>; path: string };

/**
 * What is inside a folder that a call deletes or moves (section 3 and
 * section 7 item 13), as it was when the preview was made. `sample` holds up
 * to 20 entries relative to the folder, with `/` between names and folders
 * ending in `/`; `more` is how many counted entries are not in it; when
 * `complete` is false the counts stopped early and are lower bounds.
 */
export interface FolderContents {
  files: number;
  folders: number;
  bytes: number;
  sample: string[];
  more: number;
  complete: boolean;
}

/** Section 3: at most this many entries in `contents.sample`. */
export const SAMPLE_MAX = 20;

/**
 * The text a call writes to a file (`fs.write` and `fs.edit`, section 3):
 * `new` (every line is `add`), `diff` (the changed lines with up to 3
 * unchanged lines around each change, a `gap` line for each longer unchanged
 * run) or `summary` (no lines; the call's summary says why). `added` and
 * `removed` count the whole change; `complete` is false when lines were left
 * out or a line was cut. Texts are already escaped: shown as plain text.
 */
export const CONTENT_KINDS = ['new', 'diff', 'summary'] as const;
export type ContentKind = (typeof CONTENT_KINDS)[number];
export const CONTENT_OPS = ['same', 'add', 'del', 'gap'] as const;
export type ContentOp = (typeof CONTENT_OPS)[number];
export interface ContentLine {
  op: ContentOp;
  /** Its number in the file as it is now; absent for `add` and `gap`. */
  old?: number;
  /** Its number in the file as it will be; absent for `del` and `gap`. */
  new?: number;
  text: string;
}
export interface FileContent {
  kind: ContentKind;
  lines: ContentLine[];
  added: number;
  removed: number;
  complete: boolean;
}
/** Section 3: at most this many `content` lines, of at most this many characters each, and this many together. */
export const CONTENT_LINES_MAX = 200;
export const CONTENT_LINE_CHARS = 300;
export const CONTENT_TEXT_CHARS = 12_000;

/**
 * The command a `proc.run` call will start (section 3): the program Galamay
 * resolved, the arguments exactly as the AI gave them, the command line
 * Windows passes to the program, whether it starts in the background, how
 * long Galamay waits for it, what happens to a foreground command when that
 * wait is over, and the time limit of a background one. Shown in full.
 */
export const AT_LIMIT = ['background', 'stop'] as const;
export type AtLimit = (typeof AT_LIMIT)[number];
export interface CommandPreview {
  program: string;
  args: string[];
  line: string;
  background: boolean;
  wait_secs: number;
  at_limit: AtLimit;
  limit_secs?: number;
  /** For `proc.write`: the running process the text in `line` goes to. */
  input?: string;
  /** For `proc.shell`: the terminal the line runs in. */
  terminal?: string;
}
export const COMMAND_NAME_CHARS = 32;
export const COMMAND_PROGRAM_CHARS = 1024;
export const COMMAND_LINE_CHARS = 8191;
export const COMMAND_ARGS_MAX = 100;
export const COMMAND_ARGS_CHARS = 8191;

/** One process the AI started in a chat (section 3, `processes`). Shown as text only. */
export interface ProcessEntry {
  id: string;
  command: string;
  running: boolean;
  state: string;
  started_at: number;
  running_ms: number;
  /** How an ended process ended. An older app sends none; the state's words are read then. */
  ended?: ProcessEnd;
}
export const PROCESS_ENDS = ['ok', 'failed', 'stopped'] as const;
export type ProcessEnd = (typeof PROCESS_ENDS)[number];
export const PROCESSES_MAX = 16;
export const PROCESS_ID_CHARS = 16;
export const PROCESS_COMMAND_CHARS = 256;
export const PROCESS_STATE_CHARS = 200;

/**
 * A call of a connected server's tool (section 3, `external`): the server's
 * name, the tool's name as the server gives it, and the arguments Galamay
 * will send as indented JSON (cut when `complete` is false). `read_only` and
 * `destructive` are what the server says of the tool, shown as its words.
 */
export interface ExternalPreview {
  server: string;
  tool: string;
  arguments: string;
  complete: boolean;
  read_only: boolean;
  destructive: boolean;
}
export const EXTERNAL_SERVER_CHARS = 24;
export const EXTERNAL_TOOL_CHARS = 128;
export const EXTERNAL_ARGUMENTS_CHARS = 12_000;

/** A file to attach to a `send_text` (section 3, "Attachments"). */
export interface Attachment {
  id: string;
  name: string;
  mime: string;
  bytes: number;
  sha256: string;
}
export const ATTACHMENTS_MAX = 8;
export const ATTACHMENT_ID_PATTERN = /^[a-z0-9-]{1,16}$/;
export const ATTACHMENT_NAME_CHARS = 128;
export const ATTACHMENT_MIME_CHARS = 100;
export const ATTACHMENT_BYTES_MAX = 10 * 1024 * 1024;
/** Each `attachment_part` holds this many bytes of the file, the last one fewer. */
export const ATTACHMENT_PART_BYTES = 393_216;
export const ATTACHMENT_PART_CHARS = 524_288;

export interface CallPreview {
  call_id: string;
  tool: string;
  summary: string;
  risk: Risk;
  reversible: boolean;
  reason: string;
  effects: Effect[];
  /** Names exactly what this preview shows; sent back unchanged in `decision`. */
  preview: string;
  contents?: FolderContents;
  content?: FileContent;
  /** Present exactly when `risk` is `run`, never with `content`. */
  command?: CommandPreview;
  /** Present exactly when `risk` is `external`, never with `content` or `contents`. */
  external?: ExternalPreview;
}

export interface UndoFailure {
  step: number;
  path: string;
  reason: string;
  /** What a command or another program did: it stays, and is no failure. */
  kept?: true;
}

interface Base<T extends string> {
  v: 3;
  type: T;
  id: string;
  re?: string;
}

// ---- Extension to engine -------------------------------------------------

/** Asks whether pairing is open. Carries nothing derived from the code. */
export interface PairMsg extends Base<'pair'> {
  nonce: string;
}
/** The extension's CPace share `Ya`, only right after a `pair_challenge`. */
export interface PairShareMsg extends Base<'pair_share'> {
  share: string;
}
/** The extension's tag `Ta`, only right after a `pair_reply` whose share it accepted. */
export interface PairConfirmMsg extends Base<'pair_confirm'> {
  confirm: string;
}
/**
 * The browser the extension runs in, for the app's list of connected
 * browsers. Sent in `client_info`, once per session and only after the
 * engine has proven that it holds the pairing key, never in `hello`.
 */
export interface ClientInfo {
  /** 1 to `CLIENT_BROWSER_CHARS` characters. */
  browser: string;
  /** The major version only; at most `CLIENT_VERSION_CHARS` characters. */
  browser_version?: string;
  /** At most `CLIENT_PLATFORM_CHARS` characters. */
  platform?: string;
}
export const CLIENT_BROWSER_CHARS = 32;
export const CLIENT_VERSION_CHARS = 16;
export const CLIENT_PLATFORM_CHARS = 16;
export interface HelloMsg extends Base<'hello'> {
  nonce: string;
  ext_version: string;
  /** This build knows `now` on a `say`; without it the app sends it no message of its own (section 12). */
  say_now?: boolean;
}
/** The browser's details, the first message of a session after `welcome` (see `ClientInfo`). */
export interface ClientInfoMsg extends Base<'client_info'>, ClientInfo {}
/** The proof of `K`, only after the engine's proof in `challenge` was checked. */
export interface ProveMsg extends Base<'prove'> {
  proof: string;
}
export interface ChatReadyMsg extends Base<'chat_ready'> {
  tab: number;
  provider: string;
  /** Names the conversation: 1 to 64 of A-Z a-z 0-9 _ -. */
  chat: string;
  state: AdapterState;
  /** The site's name as the extension shows it, 1 to 64 characters. */
  provider_name?: string;
  /** The conversation's title as the page shows it, at most 120 characters. */
  title?: string;
  /** Present and false only when the site has no way for Galamay to attach files. */
  can_attach?: boolean;
  /** Whether the site has given the conversation shown no id yet, such as on the page of a new chat. */
  no_id?: boolean;
}
/** The conversation's title changed (debounced); empty means it has none. Only for a chat Galamay is used in. */
export interface ChatTitleMsg extends Base<'chat_title'> {
  tab: number;
  chat: string;
  title: string;
}
/** The two modes of a site that has them (Gemini: Chat and Task). */
export const SITE_MODES = ['chat', 'task'] as const;
export type SiteMode = (typeof SITE_MODES)[number];
/** What the page of a chat tab is like now: whether its tab is in the background, and the site's mode when it has modes. Told after `chat_ready` and on every change. */
export interface ChatPageMsg extends Base<'chat_page'> {
  tab: number;
  chat: string;
  hidden: boolean;
  mode?: SiteMode;
  /** The chosen model's name as the page shows it, when the site's adapter can read it. */
  model?: string;
}
/** The most sites in one `sites` message, origins of one site, and characters of an origin or address. */
export const SITES_MAX = 32;
export const SITE_ORIGINS_MAX = 4;
export const SITE_URL_CHARS = 200;
export interface SiteEntry {
  id: string;
  name: string;
  origins: string[];
  new_chat_url: string;
}
/** The chat sites this extension supports, with the address of a new chat on each; once per session, after `client_info`. */
export interface SitesMsg extends Base<'sites'> {
  sites: SiteEntry[];
}
/** The most characters of `page_mode_result.error`. */
export const PAGE_MODE_ERROR_CHARS = 200;
/** Answers `set_page_mode`: the mode the page shows after the switch was pressed, or why it was not changed. */
export interface PageModeResultMsg extends Base<'page_mode_result'> {
  re: string;
  ok: boolean;
  mode?: SiteMode;
  error?: string;
}
/** `provider`: 1 to 32 of a-z 0-9 -. */
export const PROVIDER_ID_PATTERN = /^[a-z0-9-]{1,32}$/;
export const PROVIDER_NAME_CHARS = 64;
export const CHAT_TITLE_CHARS = 120;
/** The most characters of a model's name (`chat_page.model`). */
export const CHAT_MODEL_CHARS = 64;
export interface ChatClosedMsg extends Base<'chat_closed'> {
  tab: number;
}
export interface UserMessageMsg extends Base<'user_message'> {
  tab: number;
  text: string;
  /** Typed for a `say` with `now`: a message the app sent by itself, so not the user's act. */
  own?: true;
}
/** Section 3, "Reply size": a reply over the limit is sent without its text. */
export interface Oversize {
  chars: number;
  limit: number;
}
interface AssistantDoneBase extends Base<'assistant_done'> {
  tab: number;
  chat: string;
  turn: number;
  complete: boolean;
}
/** Exactly one of `text` and `oversize`. */
export type AssistantDoneMsg =
  | (AssistantDoneBase & { text: string; oversize?: never })
  | (AssistantDoneBase & { oversize: Oversize; text?: never });
export interface DeliveryMsg extends Base<'delivery'> {
  re: string;
  ok: boolean;
  error?: string;
}
/** A call the user decided, with the `preview` of the call preview they were shown. */
export interface DecidedCall {
  call_id: string;
  preview: string;
}
export interface DecisionMsg extends Base<'decision'> {
  task: string;
  calls: DecidedCall[];
  allow: boolean;
  remember: Remember;
}
export interface StopMsg extends Base<'stop'> {
  task: string;
}
/**
 * The user stopped one program the AI started, from the side panel. `tab` is
 * the chat tab it belongs to and `process` its id as `processes` named it; the
 * app stops it only if it belongs to that tab's chat. An older app answers
 * `unknown_type`.
 */
export interface StopProcessMsg extends Base<'stop_process'> {
  tab: number;
  process: string;
}
/** Continue: lets a paused task go on. */
export interface ResumeMsg extends Base<'resume'> {
  task: string;
}
/** Stops one running call of a task. */
export interface StopCallMsg extends Base<'stop_call'> {
  task: string;
  call_id: string;
}
export interface UndoMsg extends Base<'undo'> {
  task: string;
  step?: number;
}
export type PingMsg = Base<'ping'>;

/** The names of the six parts a probe looks for, in the order `probe_result.checks` lists them. */
export const PROBE_CHECK_NAMES = ['composer', 'send_button', 'stop_button', 'user_message', 'assistant_message', 'chat_id'] as const;
export type ProbeCheckName = (typeof PROBE_CHECK_NAMES)[number];
/** How many elements of the page a part matched right now, at most `PROBE_FOUND_MAX`; for `chat_id`, 1 or 0. */
export interface ProbeCheck {
  name: ProbeCheckName;
  found: number;
}
export const PROBE_FOUND_MAX = 999;
/** The most checks a receiver takes in one `probe_result` (the extension sends six). */
export const PROBE_CHECKS_MAX = 12;
export const PROBE_COMPOSER_CHARS_MAX = 100_000;
/** The most entries of a probe's trace (`probe_result.trace`). */
export const PROBE_TRACE_MAX = 200;
/** The most characters of one trace entry's text. */
export const PROBE_TRACE_TEXT_MAX = 160;
/** A trace text: 1 to `PROBE_TRACE_TEXT_MAX` of `a-z 0-9 space _ : + - = > < . , ( ) / #`. Fixed words, numbers and short ids only, never page content. */
export const PROBE_TRACE_TEXT_PATTERN = /^[a-z0-9 _:+\-=><.,()/#]{1,160}$/;
/** One line of the trace of what the page and the background saw and decided: `at` is the time in milliseconds since 1970. */
export interface ProbeTraceEntry {
  at: number;
  text: string;
}
/** Answers `probe`: whether the chat page still looks the way the site's adapter expects. Counts only, never page text. */
export interface ProbeResultMsg extends Base<'probe_result'> {
  re: string;
  tab: number;
  provider: string;
  ok: boolean;
  checks: ProbeCheck[];
  busy: boolean;
  composer_chars: number;
  /** Only when the `probe` asked for it (`trace: true`): at most `PROBE_TRACE_MAX` entries, oldest first. */
  trace?: ProbeTraceEntry[];
}
/** The user lowered the approval mode in the side panel; the engine refuses a higher one (`mode_refused`). */
export interface SetModeMsg extends Base<'set_mode'> {
  mode: ApprovalMode;
}
/** Asks for one part of a file named in a `send_text`; `offset` is a multiple of `ATTACHMENT_PART_BYTES`. */
export interface GetAttachmentMsg extends Base<'get_attachment'> {
  task: string;
  attachment: string;
  offset: number;
}

export type ExtensionMessage =
  | PairMsg
  | PairShareMsg
  | PairConfirmMsg
  | HelloMsg
  | ProveMsg
  | ChatReadyMsg
  | ChatClosedMsg
  | ChatTitleMsg
  | ChatPageMsg
  | SitesMsg
  | PageModeResultMsg
  | UserMessageMsg
  | AssistantDoneMsg
  | DeliveryMsg
  | DecisionMsg
  | StopMsg
  | StopProcessMsg
  | ResumeMsg
  | StopCallMsg
  | UndoMsg
  | PingMsg
  | SetModeMsg
  | GetAttachmentMsg
  | ClientInfoMsg
  | ProbeResultMsg;

// ---- Engine to extension -------------------------------------------------

/** A code is open on this engine. */
export interface PairChallengeMsg extends Base<'pair_challenge'> {
  re: string;
  nonce: string;
}
/** The engine's CPace share `Yb`. */
export interface PairReplyMsg extends Base<'pair_reply'> {
  re: string;
  share: string;
}
/** The engine checked `Ta` and stored `K`; pairing is done only if its tag `Tb` is right. */
export interface PairedMsg extends Base<'paired'> {
  re: string;
  confirm: string;
}
/** The engine's nonce and its proof of `K`. */
export interface ChallengeMsg extends Base<'challenge'> {
  re: string;
  nonce: string;
  proof: string;
}
export interface WelcomeMsg extends Base<'welcome'> {
  re: string;
  app_version: string;
  path_style: PathStyle;
  /** The version of the extension in the folder the app keeps, when it has one. */
  extension_version?: string;
}
export interface InstructionsMsg extends Base<'instructions'> {
  tab: number;
  text: string;
  /** The user's notes for the granted folders, from `[galamay notes]`, to go once with the first block of a new chat. */
  notes?: string;
  /** What the user lets the tab's chat do, to show. Changed only in the app. */
  limits?: ChatLimits;
}
/** A chat's access level, its plan mode and the groups of tools that are off (section 7). */
export interface ChatLimits {
  access: AccessLevel;
  plan: boolean;
  off: ToolGroup[];
}
export const ACCESS_LEVELS = ['read_only', 'read_write', 'full'] as const;
export type AccessLevel = (typeof ACCESS_LEVELS)[number];
export const TOOL_GROUPS = ['commands', 'git', 'web', 'servers', 'computer', 'databases'] as const;
export type ToolGroup = (typeof TOOL_GROUPS)[number];
export interface SendTextMsg extends Base<'send_text'> {
  tab: number;
  task: string;
  /** From 1, one up per new text in a task; a repeat of the same text keeps its seq. */
  seq: number;
  text: string;
  /** Files to attach to the same message; every one is fetched with `get_attachment` first. */
  attachments?: Attachment[];
  /** The conversation it belongs to, as `chat_ready` named it; an older app leaves it out. */
  chat?: string;
}
export interface CardsMsg extends Base<'cards'> {
  tab: number;
  task: string;
  cards: Card[];
}
export interface ApprovalMsg extends Base<'approval'> {
  tab: number;
  task: string;
  calls: CallPreview[];
  /**
   * Present, with `parts`, only when the waiting calls of one step did not
   * fit one frame and come as several messages (section 3, "Frame size"):
   * part 1 replaces what is shown for the task, a later part adds to it.
   */
  part?: number;
  parts?: number;
}
export interface TaskStateMsg extends Base<'task_state'> {
  tab: number;
  task: string;
  state: TaskState;
  reason?: string;
  /** The user just ended it, with Stop or Undo, in the app or here. */
  by_user?: boolean;
  activity?: TaskActivity;
  /**
   * The AI's to-do list for this task, sent after each `todo.write` and again
   * after `welcome`. Absent: nothing new about it (an older app never sends it).
   */
  todo?: TaskTodo;
}

/** The states of one item of the AI's to-do list. */
export const TODO_STATUSES = ['todo', 'doing', 'done'] as const;
export type TodoStatus = (typeof TODO_STATUSES)[number];
export interface TodoItem {
  text: string;
  status: TodoStatus;
}
export interface TaskTodo {
  items: TodoItem[];
}
/** At most this many items, each of 1 to this many characters (after masking). */
export const TODO_ITEMS_MAX = 50;
export const TODO_TEXT_CHARS = 300;
/**
 * Ends what the engine sends right after `welcome` (section 3, "After
 * welcome"): every task it knows was named before it, so a task the
 * extension holds that was not named is gone. `tasks` is how many were named.
 */
export interface SyncedMsg extends Base<'synced'> {
  tasks: number;
}
export interface UndoReportMsg extends Base<'undo_report'> {
  re: string;
  task: string;
  restored: number;
  /** At most 100 failed steps (section 3, "Frame size"). */
  failed: UndoFailure[];
  /** How many more steps could not be restored and are not listed; absent when none. */
  more_failed?: number;
}
/** One part of an attachment, as standard base64; `last` ends the file. */
export interface AttachmentPartMsg extends Base<'attachment_part'> {
  re: string;
  task: string;
  attachment: string;
  offset: number;
  data: string;
  last: boolean;
}
/** Limits of the user's saved prompts (section 6, "Prompt library"). */
export const PROMPTS_MAX = 100;
export const PROMPT_NAME_CHARS = 32;
export const PROMPT_CHARS = 8_000;
export const PROMPTS_CHARS = 100_000;

/** One prompt of the user's library: a name of `a-z 0-9 - _` and its text. */
export interface SavedPrompt {
  name: string;
  text: string;
}

/** The user's attachment settings and saved prompts in the desktop app. */
export interface SettingsMsg extends Base<'settings'> {
  long_results_as_file: boolean;
  ai_attachments: boolean;
  /** Absent when the user has none. */
  prompts?: SavedPrompt[];
  /** The language the app's window shows, as a BCP 47 tag; absent when the app named none. */
  language?: string;
}
/** The processes of a chat, newest first, running ones first; the newest message replaces what is shown. */
export interface ProcessesMsg extends Base<'processes'> {
  tab: number;
  chat: string;
  list: ProcessEntry[];
}
/** The approval mode in force: first after `welcome`, on every change, and with `re` as the answer to `set_mode`. */
export interface ModeMsg extends Base<'mode'> {
  re?: string;
  mode: ApprovalMode;
}
/** The most characters of a `say` text. */
export const SAY_CHARS = 8000;
/** Type `text` into the message box of `tab` and send it as a message the user wrote (section 3 and 10). Answered with `delivery`. */
export interface SayMsg extends Base<'say'> {
  tab: number;
  text: string;
  /** The conversation the tab must still show, as `chat_ready` named it; absent for any. */
  chat?: string;
  /** Type it at once or answer `chat_busy` at once, never later. Set on the messages the app sends by itself (section 12). */
  now?: boolean;
}
/** Asks the page of `tab` to press the site's mode switch; answered with `page_mode_result`. Without `any_chat`, only an empty new chat is switched. */
export interface SetPageModeMsg extends Base<'set_page_mode'> {
  tab: number;
  mode: SiteMode;
  any_chat?: boolean;
}
/** Asks whether the page of `tab` still looks the way its adapter expects; answered with `probe_result`. */
export interface ProbeMsg extends Base<'probe'> {
  tab: number;
  /** Asks for the trace of the page and the extension for this tab too (see `ProbeResultMsg.trace`). Absent or false: no trace. */
  trace?: boolean;
}
export interface PongMsg extends Base<'pong'> {
  re: string;
}
export interface ErrorMsg extends Base<'error'> {
  code: string;
  message: string;
  /** With code `pairing_closed` only: why (section 2, "Why pairing is closed"). May be a value this version does not know. */
  cause?: string;
}

export type EngineMessage =
  | PairChallengeMsg
  | PairReplyMsg
  | PairedMsg
  | ChallengeMsg
  | WelcomeMsg
  | InstructionsMsg
  | SendTextMsg
  | CardsMsg
  | ApprovalMsg
  | TaskStateMsg
  | SyncedMsg
  | UndoReportMsg
  | ModeMsg
  | ProcessesMsg
  | AttachmentPartMsg
  | SettingsMsg
  | ProbeMsg
  | SetPageModeMsg
  | SayMsg
  | PongMsg
  | ErrorMsg;

export type EngineMessageType = EngineMessage['type'];
export type ExtensionMessageType = ExtensionMessage['type'];

/** The messages of the pairing and session exchanges: never sent or taken after `welcome`. */
export const EXCHANGE_TYPES: readonly string[] = Object.freeze([
  'pair',
  'pair_share',
  'pair_confirm',
  'hello',
  'prove',
  'pair_challenge',
  'pair_reply',
  'paired',
  'challenge',
  'welcome',
]);

/** An outgoing message before the link client stamps `v` and `id` on it. */
export type Outgoing<M extends ExtensionMessage = ExtensionMessage> = M extends ExtensionMessage
  ? Omit<M, 'v' | 'id'>
  : never;