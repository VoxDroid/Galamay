/**
 * Wire types for the local link, docs/protocol.md section 3 (protocol version 1).
 *
 * These types describe messages after validation. Nothing that arrives on the
 * socket may be used as one of these types before it has passed through
 * `parseEngineMessage` in `./validate.ts`.
 */

export const PROTOCOL_VERSION = 1 as const;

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

export const RISKS = ['write', 'delete', 'overwrite'] as const;
export type Risk = (typeof RISKS)[number];

/** Section 3: the form of a `chat` value. */
export const CHAT_ID_PATTERN = /^[A-Za-z0-9_-]{1,64}$/;

export const REMEMBER = ['once', 'task'] as const;
export type Remember = (typeof REMEMBER)[number];

export const ERROR_CODES = [
  'bad_version',
  'unknown_type',
  'bad_message',
  'unauthorized',
  'pairing_closed',
  'bad_code',
  'unknown_tab',
  'unknown_task',
  'busy',
  'internal',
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
}

export const EFFECT_OPS = ['list', 'stat', 'read', 'mkdir', 'write', 'overwrite', 'copy', 'move', 'delete'] as const;
export type EffectOp = (typeof EFFECT_OPS)[number];
/** The operations that take a source and a target; every other one takes one path. */
export const TWO_PATH_OPS = ['copy', 'move'] as const;
export type TwoPathOp = (typeof TWO_PATH_OPS)[number];

/** One effect of a call: `copy` and `move` carry `from` and `to`, every other op carries `path`. */
export type Effect = { op: TwoPathOp; from: string; to: string } | { op: Exclude<EffectOp, TwoPathOp>; path: string };

export interface CallPreview {
  call_id: string;
  tool: string;
  summary: string;
  risk: Risk;
  reversible: boolean;
  reason: string;
  effects: Effect[];
}

export interface UndoFailure {
  step: number;
  path: string;
  reason: string;
}

interface Base<T extends string> {
  v: 1;
  type: T;
  id: string;
  re?: string;
}

// ---- Extension to engine -------------------------------------------------

export interface PairMsg extends Base<'pair'> {
  code: string;
}
export interface HelloMsg extends Base<'hello'> {
  token: string;
  ext_version: string;
}
export interface ChatReadyMsg extends Base<'chat_ready'> {
  tab: number;
  provider: string;
  /** Names the conversation: 1 to 64 of A-Z a-z 0-9 _ -. */
  chat: string;
  state: AdapterState;
}
export interface ChatClosedMsg extends Base<'chat_closed'> {
  tab: number;
}
export interface UserMessageMsg extends Base<'user_message'> {
  tab: number;
  text: string;
}
export interface AssistantDoneMsg extends Base<'assistant_done'> {
  tab: number;
  chat: string;
  turn: number;
  text: string;
  complete: boolean;
}
export interface DeliveryMsg extends Base<'delivery'> {
  re: string;
  ok: boolean;
  error?: string;
}
export interface DecisionMsg extends Base<'decision'> {
  task: string;
  call_ids: string[];
  allow: boolean;
  remember: Remember;
}
export interface StopMsg extends Base<'stop'> {
  task: string;
}
export interface UndoMsg extends Base<'undo'> {
  task: string;
  step?: number;
}
export type PingMsg = Base<'ping'>;

export type ExtensionMessage =
  | PairMsg
  | HelloMsg
  | ChatReadyMsg
  | ChatClosedMsg
  | UserMessageMsg
  | AssistantDoneMsg
  | DeliveryMsg
  | DecisionMsg
  | StopMsg
  | UndoMsg
  | PingMsg;

// ---- Engine to extension -------------------------------------------------

export interface PairedMsg extends Base<'paired'> {
  re: string;
  token: string;
}
export interface WelcomeMsg extends Base<'welcome'> {
  re: string;
  app_version: string;
}
export interface InstructionsMsg extends Base<'instructions'> {
  tab: number;
  text: string;
}
export interface SendTextMsg extends Base<'send_text'> {
  tab: number;
  task: string;
  /** From 1, one up per new text in a task; a repeat of the same text keeps its seq. */
  seq: number;
  text: string;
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
}
export interface TaskStateMsg extends Base<'task_state'> {
  tab: number;
  task: string;
  state: TaskState;
  reason?: string;
}
export interface UndoReportMsg extends Base<'undo_report'> {
  re: string;
  task: string;
  restored: number;
  failed: UndoFailure[];
}
export interface PongMsg extends Base<'pong'> {
  re: string;
}
export interface ErrorMsg extends Base<'error'> {
  code: string;
  message: string;
}

export type EngineMessage =
  | PairedMsg
  | WelcomeMsg
  | InstructionsMsg
  | SendTextMsg
  | CardsMsg
  | ApprovalMsg
  | TaskStateMsg
  | UndoReportMsg
  | PongMsg
  | ErrorMsg;

export type EngineMessageType = EngineMessage['type'];
export type ExtensionMessageType = ExtensionMessage['type'];

/** An outgoing message before the link client stamps `v` and `id` on it. */
export type Outgoing<M extends ExtensionMessage = ExtensionMessage> = M extends ExtensionMessage
  ? Omit<M, 'v' | 'id'>
  : never;
