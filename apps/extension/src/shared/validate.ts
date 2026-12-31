/**
 * Runtime validation of wire messages (docs/protocol.md section 3).
 *
 * The socket is not trusted. `parseEngineMessage` accepts raw frame data and
 * returns either a freshly built, fully typed message (only known fields are
 * copied, so extra fields and odd keys such as `__proto__` never travel
 * further) or a reason for rejecting it.
 */
import {
  ADAPTER_STATES,
  CALL_ID_CHARS,
  CARD_ID_CHARS,
  CARD_PATH_CHARS,
  CARD_PATHS_MAX,
  ALLOWING_MODES,
  APPROVAL_MODES,
  CARD_STATUSES,
  ACTIVITY_CHARS,
  ENGINE_ACTIVITY_KINDS,
  PROGRESS_MESSAGE_CHARS,
  CAUSE_CHARS,
  CHAT_ID_PATTERN,
  CHAT_MODEL_CHARS,
  CHAT_TITLE_CHARS,
  CLIENT_BROWSER_CHARS,
  CLIENT_PLATFORM_CHARS,
  CLIENT_VERSION_CHARS,
  PROBE_CHECK_NAMES,
  PROBE_CHECKS_MAX,
  PROBE_TRACE_MAX,
  PROBE_TRACE_TEXT_PATTERN,
  SAY_CHARS,
  SITE_URL_CHARS,
  ACTIVITY_WHYS,
  PAGE_MODE_ERROR_CHARS,
  SITE_MODES,
  SITES_MAX,
  SITE_ORIGINS_MAX,
  PROBE_COMPOSER_CHARS_MAX,
  PROBE_FOUND_MAX,
  PROVIDER_ID_PATTERN,
  PROVIDER_NAME_CHARS,
  AT_LIMIT,
  ATTACHMENTS_MAX,
  ATTACHMENT_BYTES_MAX,
  ATTACHMENT_ID_PATTERN,
  ATTACHMENT_MIME_CHARS,
  ATTACHMENT_NAME_CHARS,
  ATTACHMENT_PART_BYTES,
  ATTACHMENT_PART_CHARS,
  EXTERNAL_ARGUMENTS_CHARS,
  EXTERNAL_SERVER_CHARS,
  EXTERNAL_TOOL_CHARS,
  COMMAND_ARGS_CHARS,
  COMMAND_ARGS_MAX,
  COMMAND_LINE_CHARS,
  COMMAND_NAME_CHARS,
  COMMAND_PROGRAM_CHARS,
  PROCESSES_MAX,
  PROCESS_COMMAND_CHARS,
  PROCESS_ID_CHARS,
  PROCESS_STATE_CHARS,
  CONTENT_KINDS,
  CONTENT_LINE_CHARS,
  CONTENT_LINES_MAX,
  CONTENT_OPS,
  CONTENT_TEXT_CHARS,
  DETAIL_CHARS,
  DETAIL_ITEM_CHARS,
  DETAIL_ITEMS_MAX,
  DETAIL_KINDS,
  EFFECT_OPS,
  ID_CHARS,
  INSTRUCTIONS_CHARS,
  NOTES_CHARS,
  NOTES_START,
  NOTE_CHARS,
  PREVIEW_EFFECTS_MAX,
  PREVIEW_PATH_CHARS,
  PREVIEW_TEXT_CHARS,
  SEND_TEXT_CHARS,
  TOOL_CHARS,
  TWO_PATH_OPS,
  MAX_FRAME_BYTES,
  PATH_STYLES,
  PROTOCOL_VERSION,
  REMEMBER,
  RISKS,
  SAMPLE_MAX,
  SUMMARY_CHARS,
  TASK_STATES,
  UNDO_FAILURES_MAX,
  UNDO_PATH_CHARS,
  UNDO_REASON_CHARS,
  type Card,
  type CardDetail,
  type CallPreview,
  type CommandPreview,
  type ChatLimits,
  ACCESS_LEVELS,
  TOOL_GROUPS,
  type Attachment,
  type ExternalPreview,
  type ProcessEntry,
  type ContentLine,
  type FileContent,
  type Effect,
  type EffectOp,
  type TwoPathOp,
  type EngineMessage,
  type ExtensionMessage,
  type FolderContents,
  type UndoFailure,
  type TaskStateMsg,
  type ActivityWhy,
  PROCESS_ENDS,
  TODO_ITEMS_MAX,
  TODO_STATUSES,
  TODO_TEXT_CHARS,
  type ProcessEnd,
  type TaskTodo,
  PROMPT_CHARS,
  PROMPT_NAME_CHARS,
  PROMPTS_CHARS,
  PROMPTS_MAX,
  type SavedPrompt,
} from './protocol.ts';
import { newChatUrlOk, siteOriginOk } from './sites.ts';
import { isB64Value, isTagValue } from './auth.ts';

export type Result<T> = { ok: true; value: T } | { ok: false; error: string };

/**
 * Bounds of fields the spec does not bound itself, set so that no message
 * within the 1 MiB frame breaks them: they keep a hostile engine from
 * exhausting memory and never refuse a message the engine may send. The
 * bounds the spec gives (section 3, "Frame size") are in ./protocol.ts and
 * strict: a message that breaks any of them is refused as a whole, and
 * nothing in it is cut to fit.
 */
export const LIMITS = Object.freeze({
  taskMax: 256,
  shortTextMax: 4096,
  longTextMax: MAX_FRAME_BYTES,
  /** One card takes more than 64 bytes of JSON, so a frame holds fewer. */
  cardsMax: MAX_FRAME_BYTES / 64,
  /** Section 4: a reply holds at most 50 calls. */
  callsMax: 50,
  itemsMax: 10_000,
  pathMax: 32_768,
  codeMax: 64,
});

/** Characters as section 3 counts them (Unicode scalar values), not UTF-16 units. */
function chars(o: Obj, key: string, path: string, min: number, max: number): string {
  // A string within `max` UTF-16 units is within `max` characters; only longer ones need counting.
  const v = str(o, key, path, 0, max * 2);
  if (v.length > max && charCount(v) > max) fail(`${path}.${key}`, `must have at most ${max} characters`);
  if (min > 0 && charCount(v) < min) fail(`${path}.${key}`, `must have at least ${min} characters`);
  return v;
}

/** The number of characters (code points) of `s`. */
function charCount(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      const d = s.charCodeAt(i + 1);
      if (d >= 0xdc00 && d <= 0xdfff) i++;
    }
    n++;
  }
  return n;
}

/** `instructions.notes`: the user's notes block, which starts with its own first line. */
function notesText(o: Obj, p: string): string {
  const v = chars(o, 'notes', p, 1, NOTES_CHARS);
  if (!v.startsWith(NOTES_START)) fail(`${p}.notes`, `must start with ${NOTES_START}`);
  return v;
}

class Invalid extends Error {}

function fail(path: string, what: string): never {
  throw new Invalid(`${path}: ${what}`);
}

type Obj = Record<string, unknown>;

function isObject(x: unknown): x is Obj {
  return typeof x === 'object' && x !== null && !Array.isArray(x);
}

function own(o: Obj, key: string): unknown {
  return Object.prototype.hasOwnProperty.call(o, key) ? o[key] : undefined;
}

function has(o: Obj, key: string): boolean {
  return Object.prototype.hasOwnProperty.call(o, key) && o[key] !== undefined;
}

function str(o: Obj, key: string, path: string, min: number, max: number): string {
  const v = own(o, key);
  if (typeof v !== 'string') fail(`${path}.${key}`, 'must be a string');
  if (v.length < min) fail(`${path}.${key}`, `must have at least ${min} characters`);
  if (v.length > max) fail(`${path}.${key}`, `must have at most ${max} characters`);
  return v;
}

function optStr(o: Obj, key: string, path: string, max: number): string | undefined {
  return has(o, key) ? str(o, key, path, 0, max) : undefined;
}

function bool(o: Obj, key: string, path: string): boolean {
  const v = own(o, key);
  if (typeof v !== 'boolean') fail(`${path}.${key}`, 'must be a boolean');
  return v;
}

function intUpTo(o: Obj, key: string, path: string, min: number, max: number): number {
  const v = int(o, key, path, min);
  if (v > max) fail(`${path}.${key}`, `must be at most ${max}`);
  return v;
}

function int(o: Obj, key: string, path: string, min: number): number {
  const v = own(o, key);
  if (typeof v !== 'number' || !Number.isSafeInteger(v)) fail(`${path}.${key}`, 'must be an integer');
  if (v < min) fail(`${path}.${key}`, `must be at least ${min}`);
  return v;
}

function oneOf<T extends string>(o: Obj, key: string, path: string, allowed: readonly T[]): T {
  const v = own(o, key);
  if (typeof v !== 'string' || !(allowed as readonly string[]).includes(v)) {
    fail(`${path}.${key}`, `must be one of ${allowed.join(', ')}`);
  }
  return v as T;
}

function arr(o: Obj, key: string, path: string, min: number, max: number): unknown[] {
  const v = own(o, key);
  if (!Array.isArray(v)) fail(`${path}.${key}`, 'must be an array');
  if (v.length < min) fail(`${path}.${key}`, `must have at least ${min} entries`);
  if (v.length > max) fail(`${path}.${key}`, `must have at most ${max} entries`);
  return v;
}

function obj(v: unknown, path: string): Obj {
  if (!isObject(v)) fail(path, 'must be an object');
  return v;
}

/** A nonce, share, proof or preview: 43 base64url characters that decode to 32 bytes. */
function b64(o: Obj, key: string, path: string): string {
  const v = own(o, key);
  if (typeof v !== 'string' || !isB64Value(v)) fail(`${path}.${key}`, 'must be 43 base64url characters (32 bytes)');
  return v;
}

/** A pairing tag: 86 base64url characters that decode to 64 bytes. */
function tag(o: Obj, key: string, path: string): string {
  const v = own(o, key);
  if (typeof v !== 'string' || !isTagValue(v)) fail(`${path}.${key}`, 'must be 86 base64url characters (64 bytes)');
  return v;
}

const tab = (o: Obj, p: string): number => int(o, 'tab', p, 0);
const task = (o: Obj, p: string): string => str(o, 'task', p, 1, LIMITS.taskMax);

function chat(o: Obj, p: string): string {
  const v = str(o, 'chat', p, 1, 64);
  if (!CHAT_ID_PATTERN.test(v)) fail(`${p}.chat`, 'must use only A-Z a-z 0-9 _ -');
  return v;
}

function detail(v: unknown, path: string): CardDetail {
  const o = obj(v, path);
  const d: CardDetail = { kind: oneOf(o, 'kind', path, DETAIL_KINDS) };
  if (has(o, 'text')) d.text = chars(o, 'text', path, 0, DETAIL_CHARS);
  if (has(o, 'items')) {
    const items = arr(o, 'items', path, 0, DETAIL_ITEMS_MAX);
    d.items = items.map((_, i) => chars(items as unknown as Obj, String(i), `${path}.items`, 0, DETAIL_ITEM_CHARS));
  }
  // Section 3, "Frame size": `text` and `items` together.
  const total = charCount(d.text ?? '') + (d.items ?? []).reduce((n, s) => n + charCount(s), 0);
  if (total > DETAIL_CHARS) fail(path, `text and items must have at most ${DETAIL_CHARS} characters together`);
  return d;
}

function card(v: unknown, path: string): Card {
  const o = obj(v, path);
  const c: Card = {
    id: chars(o, 'id', path, 1, CARD_ID_CHARS),
    call_id: chars(o, 'call_id', path, 1, CALL_ID_CHARS),
    tool: chars(o, 'tool', path, 1, TOOL_CHARS),
    summary: chars(o, 'summary', path, 0, SUMMARY_CHARS),
    status: oneOf(o, 'status', path, CARD_STATUSES),
    reversible: bool(o, 'reversible', path),
  };
  if (has(o, 'detail')) c.detail = detail(o['detail'], `${path}.detail`);
  if (has(o, 'raw')) c.raw = chars(o, 'raw', path, 0, DETAIL_CHARS);
  // Section 3: never `manual`; any other value makes the message invalid.
  if (has(o, 'allowed_by_mode')) c.allowed_by_mode = oneOf(o, 'allowed_by_mode', path, ALLOWING_MODES);
  // The engine checks only the upper limit (crates/galamay-protocol/src/wire.rs, Card::check); an empty one names nothing and is not shown.
  if (has(o, 'skipped_after')) c.skipped_after = chars(o, 'skipped_after', path, 0, CALL_ID_CHARS);
  if (has(o, 'started_at')) c.started_at = int(o, 'started_at', path, 0);
  if (has(o, 'ends_at')) c.ends_at = int(o, 'ends_at', path, 0);
  if (has(o, 'progress')) {
    const at = `${path}.progress`;
    const pr = obj(o['progress'], at);
    const progress: Card['progress'] = { done: int(pr, 'done', at, 0) };
    if (has(pr, 'total')) progress.total = int(pr, 'total', at, 0);
    if (has(pr, 'message')) progress.message = chars(pr, 'message', at, 0, PROGRESS_MESSAGE_CHARS);
    c.progress = progress;
  }
  if (has(o, 'paths')) {
    const at = `${path}.paths`;
    c.paths = arr(o, 'paths', path, 0, CARD_PATHS_MAX).map((s, i) => {
      if (typeof s !== 'string' || s.length === 0) fail(`${at}[${i}]`, 'must be a path');
      if (s.length > CARD_PATH_CHARS && charCount(s) > CARD_PATH_CHARS) fail(`${at}[${i}]`, `must have at most ${CARD_PATH_CHARS} characters`);
      return s;
    });
  }
  return c;
}

/**
 * An effect must have exactly the fields of its op: `from` and `to` for
 * `copy` and `move`, `path` for every other op. Anything else is rejected,
 * so the approval view never shows a half-understood effect.
 */
function effect(v: unknown, path: string): Effect {
  const o = obj(v, path);
  const op = oneOf(o, 'op', path, EFFECT_OPS);
  const twoPath = (TWO_PATH_OPS as readonly string[]).includes(op);
  const allowed = twoPath ? ['op', 'from', 'to'] : ['op', 'path'];
  for (const key of Object.keys(o)) {
    if (!allowed.includes(key)) fail(`${path}.${key.slice(0, 64)}`, `does not belong to a ${op} effect`);
  }
  const p = (key: string): string => chars(o, key, path, 1, PREVIEW_PATH_CHARS);
  if (twoPath) return { op: op as TwoPathOp, from: p('from'), to: p('to') };
  return { op: op as Exclude<EffectOp, TwoPathOp>, path: p('path') };
}

function contents(v: unknown, path: string): FolderContents {
  const o = obj(v, path);
  return {
    files: int(o, 'files', path, 0),
    folders: int(o, 'folders', path, 0),
    bytes: int(o, 'bytes', path, 0),
    sample: arr(o, 'sample', path, 0, SAMPLE_MAX).map((s, i) => {
      if (typeof s !== 'string' || s.length === 0) fail(`${path}.sample[${i}]`, 'must be a path');
      if (s.length > PREVIEW_PATH_CHARS && charCount(s) > PREVIEW_PATH_CHARS) fail(`${path}.sample[${i}]`, `must have at most ${PREVIEW_PATH_CHARS} characters`);
      return s;
    }),
    more: int(o, 'more', path, 0),
    complete: bool(o, 'complete', path),
  };
}

function fileContent(v: unknown, path: string): FileContent {
  const o = obj(v, path);
  const kind = oneOf(o, 'kind', path, CONTENT_KINDS);
  let total = 0;
  const lines = arr(o, 'lines', path, 0, CONTENT_LINES_MAX).map((l, i): ContentLine => {
    const at = `${path}.lines[${i}]`;
    const lo = obj(l, at);
    const line: ContentLine = { op: oneOf(lo, 'op', at, CONTENT_OPS), text: chars(lo, 'text', at, 0, CONTENT_LINE_CHARS) };
    if (has(lo, 'old')) line.old = int(lo, 'old', at, 1);
    if (has(lo, 'new')) line.new = int(lo, 'new', at, 1);
    total += charCount(line.text);
    return line;
  });
  if (total > CONTENT_TEXT_CHARS) fail(`${path}.lines`, `texts must have at most ${CONTENT_TEXT_CHARS} characters together`);
  return { kind, lines, added: int(o, 'added', path, 0), removed: int(o, 'removed', path, 0), complete: bool(o, 'complete', path) };
}

function attachmentId(o: Obj, p: string): string {
  const id = str(o, 'attachment', p, 1, 16);
  if (!ATTACHMENT_ID_PATTERN.test(id)) fail(`${p}.attachment`, 'must be 1 to 16 of a-z 0-9 -');
  return id;
}

function attachments(o: Obj, p: string): Attachment[] {
  const list = arr(o, 'attachments', p, 0, ATTACHMENTS_MAX).map((a, i) => attachment(a, `${p}.attachments[${i}]`));
  if (new Set(list.map((a) => a.id)).size !== list.length) fail(`${p}.attachments`, 'must not name a file twice');
  return list;
}

/** What the chat may do. A group this version does not know is left out: it is only shown. */
function prompts(o: Obj, path: string): SavedPrompt[] {
  const list = arr(o, 'prompts', path, 1, PROMPTS_MAX).map((v, i) => {
    const at = `${path}.prompts[${i}]`;
    const x = obj(v, at);
    const name = str(x, 'name', at, 1, PROMPT_NAME_CHARS);
    if (!/^[a-z0-9_-]+$/.test(name)) fail(`${at}.name`, 'must be a-z, 0-9, - and _');
    return { name, text: chars(x, 'text', at, 1, PROMPT_CHARS) };
  });
  if (new Set(list.map((x) => x.name)).size !== list.length) fail(`${path}.prompts`, 'names must differ');
  if (list.reduce((n, x) => n + Array.from(x.text).length, 0) > PROMPTS_CHARS) fail(`${path}.prompts`, 'are too long together');
  return list;
}

function limits(v: unknown, path: string): ChatLimits {
  const o = obj(v, path);
  const off = has(o, 'off') ? arr(o, 'off', path, 0, 64) : [];
  return {
    access: oneOf(o, 'access', path, ACCESS_LEVELS),
    plan: bool(o, 'plan', path),
    off: TOOL_GROUPS.filter((g) => off.includes(g)),
  };
}

function command(v: unknown, path: string): CommandPreview {
  const o = obj(v, path);
  let together = 0;
  const args = arr(o, 'args', path, 0, COMMAND_ARGS_MAX).map((a, i) => {
    if (typeof a !== 'string') fail(`${path}.args[${i}]`, 'must be a string');
    together += charCount(a);
    return a;
  });
  if (together > COMMAND_ARGS_CHARS) fail(`${path}.args`, `must have at most ${COMMAND_ARGS_CHARS} characters together`);
  const c: CommandPreview = {
    program: chars(o, 'program', path, 1, COMMAND_PROGRAM_CHARS),
    args,
    line: chars(o, 'line', path, 1, COMMAND_LINE_CHARS),
    background: bool(o, 'background', path),
    wait_secs: int(o, 'wait_secs', path, 0),
    at_limit: oneOf(o, 'at_limit', path, AT_LIMIT),
  };
  if (has(o, 'limit_secs')) c.limit_secs = int(o, 'limit_secs', path, 0);
  for (const k of ['input', 'terminal'] as const) {
    if (!has(o, k)) continue;
    const name = chars(o, k, path, 1, COMMAND_NAME_CHARS);
    if (!/^[A-Za-z0-9_-]+$/.test(name)) fail(`${path}.${k}`, 'must hold only letters, digits, _ and -');
    c[k] = name;
  }
  if (c.input !== undefined && c.terminal !== undefined) fail(path, 'must not have both input and terminal');
  return c;
}

function external(v: unknown, path: string): ExternalPreview {
  const o = obj(v, path);
  return {
    server: chars(o, 'server', path, 1, EXTERNAL_SERVER_CHARS),
    tool: chars(o, 'tool', path, 1, EXTERNAL_TOOL_CHARS),
    arguments: chars(o, 'arguments', path, 0, EXTERNAL_ARGUMENTS_CHARS),
    complete: bool(o, 'complete', path),
    read_only: bool(o, 'read_only', path),
    destructive: bool(o, 'destructive', path),
  };
}

/** A plain file name: no folder, none of `/ \ : * ? " < > |`, no control character. */
// eslint-disable-next-line no-control-regex -- control characters are exactly what is refused
const FILE_NAME_REFUSED = /[/\\:*?"<>|\u0000-\u001f\u007f]/;
const SHA256_HEX = /^[0-9a-f]{64}$/;
const STD_BASE64 = /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/;

function attachment(v: unknown, path: string): Attachment {
  const o = obj(v, path);
  const id = str(o, 'id', path, 1, 16);
  if (!ATTACHMENT_ID_PATTERN.test(id)) fail(`${path}.id`, 'must be 1 to 16 of a-z 0-9 -');
  const name = chars(o, 'name', path, 1, ATTACHMENT_NAME_CHARS);
  if (FILE_NAME_REFUSED.test(name) || name === '.' || name === '..') fail(`${path}.name`, 'must be a plain file name');
  const sha256 = str(o, 'sha256', path, 64, 64);
  if (!SHA256_HEX.test(sha256)) fail(`${path}.sha256`, 'must be 64 lowercase hex digits');
  return { id, name, mime: chars(o, 'mime', path, 1, ATTACHMENT_MIME_CHARS), bytes: intUpTo(o, 'bytes', path, 0, ATTACHMENT_BYTES_MAX), sha256 };
}

function todoList(v: unknown, path: string): TaskTodo {
  const o = obj(v, path);
  return {
    items: arr(o, 'items', path, 0, TODO_ITEMS_MAX).map((e, i) => {
      const at = `${path}.items[${i}]`;
      const item = obj(e, at);
      return { text: chars(item, 'text', at, 1, TODO_TEXT_CHARS), status: oneOf(item, 'status', at, TODO_STATUSES) };
    }),
  };
}

/** The list as a field of a task state, or nothing for one this version cannot read (a newer app's). */
function readableTodo(v: unknown, path: string): { todo?: TaskTodo } {
  try {
    return { todo: todoList(v, path) };
  } catch {
    return {};
  }
}

function processEntry(v: unknown, path: string): ProcessEntry {
  const o = obj(v, path);
  // A way of ending this version does not know is left out, not refused.
  const ended = own(o, 'ended');
  return {
    ...((PROCESS_ENDS as readonly unknown[]).includes(ended) ? { ended: ended as ProcessEnd } : {}),
    id: chars(o, 'id', path, 1, PROCESS_ID_CHARS),
    command: chars(o, 'command', path, 0, PROCESS_COMMAND_CHARS),
    running: bool(o, 'running', path),
    state: chars(o, 'state', path, 0, PROCESS_STATE_CHARS),
    started_at: int(o, 'started_at', path, 0),
    running_ms: int(o, 'running_ms', path, 0),
  };
}

function callPreview(v: unknown, path: string): CallPreview {
  const o = obj(v, path);
  const c: CallPreview = {
    call_id: chars(o, 'call_id', path, 1, CALL_ID_CHARS),
    tool: chars(o, 'tool', path, 1, TOOL_CHARS),
    summary: chars(o, 'summary', path, 0, SUMMARY_CHARS),
    risk: oneOf(o, 'risk', path, RISKS),
    reversible: bool(o, 'reversible', path),
    reason: chars(o, 'reason', path, 0, SUMMARY_CHARS),
    effects: arr(o, 'effects', path, 0, PREVIEW_EFFECTS_MAX).map((e, i) => effect(e, `${path}.effects[${i}]`)),
    preview: b64(o, 'preview', path),
  };
  if (has(o, 'contents')) c.contents = contents(o['contents'], `${path}.contents`);
  if (has(o, 'content')) c.content = fileContent(o['content'], `${path}.content`);
  if (has(o, 'command')) c.command = command(o['command'], `${path}.command`);
  if (has(o, 'external')) c.external = external(o['external'], `${path}.external`);
  // Section 3: `external` exactly when the risk is `external`, and never with `content` or `contents`.
  if ((c.risk === 'external') !== (c.external !== undefined)) fail(`${path}.external`, 'must be present exactly when the risk is external');
  if (c.external && (c.content || c.contents)) fail(`${path}.external`, 'must not come with content or contents');
  // Section 3: `command` exactly when the risk is `run`, and never with `content`.
  if ((c.risk === 'run') !== (c.command !== undefined)) fail(`${path}.command`, 'must be present exactly when the risk is run');
  if (c.command && c.content) fail(`${path}.content`, 'must not come with a command');
  // Section 3 and section 7 item 14: the texts of one preview together.
  let text = charCount(c.summary) + charCount(c.reason);
  for (const e of c.effects) {
    text += e.op.length + ('path' in e ? charCount(e.path) : charCount(e.from) + charCount(e.to));
  }
  for (const s of c.contents?.sample ?? []) text += charCount(s);
  if (text > PREVIEW_TEXT_CHARS) fail(path, `texts must have at most ${PREVIEW_TEXT_CHARS} characters together`);
  return c;
}

function undoFailure(v: unknown, path: string): UndoFailure {
  const o = obj(v, path);
  return {
    step: int(o, 'step', path, 0),
    path: chars(o, 'path', path, 0, UNDO_PATH_CHARS),
    reason: chars(o, 'reason', path, 0, UNDO_REASON_CHARS),
    ...(own(o, 'kept') === true ? { kept: true } : {}),
  };
}

/** A name the browser gives (browser, version, platform): no control characters; the browser's own name not blank either. */
function plainName(v: string, path: string, notBlank: boolean): string {
  if (/\p{Cc}/u.test(v)) fail(path, 'must have no control characters');
  if (notBlank && v.trim() === '') fail(path, 'must not be blank');
  return v;
}

/** Checks the envelope shared by every message and returns its parts. */
function envelope(o: Obj): { type: string; id: string; re?: string } {
  const v = own(o, 'v');
  if (v !== PROTOCOL_VERSION) fail('$.v', `must be ${PROTOCOL_VERSION}`);
  const type = str(o, 'type', '$', 1, 64);
  const id = chars(o, 'id', '$', 1, ID_CHARS);
  const re = has(o, 're') ? chars(o, 're', '$', 1, ID_CHARS) : undefined;
  return re === undefined ? { type, id } : { type, id, re };
}

function requireRe(re: string | undefined): string {
  if (re === undefined) fail('$.re', 'is required');
  return re;
}

function buildEngine(o: Obj): EngineMessage {
  const { type, id, re } = envelope(o);
  const p = '$';
  const base = re === undefined ? { v: PROTOCOL_VERSION, id } : { v: PROTOCOL_VERSION, id, re };
  switch (type) {
    case 'pair_challenge':
      return { ...base, type, re: requireRe(re), nonce: b64(o, 'nonce', p) };
    case 'pair_reply':
      return { ...base, type, re: requireRe(re), share: b64(o, 'share', p) };
    case 'paired':
      return { ...base, type, re: requireRe(re), confirm: tag(o, 'confirm', p) };
    case 'challenge':
      return { ...base, type, re: requireRe(re), nonce: b64(o, 'nonce', p), proof: b64(o, 'proof', p) };
    case 'welcome':
      return {
        ...base,
        type,
        re: requireRe(re),
        app_version: str(o, 'app_version', p, 0, 128),
        path_style: oneOf(o, 'path_style', p, PATH_STYLES),
        ...(has(o, 'extension_version') ? { extension_version: str(o, 'extension_version', p, 0, 128) } : {}),
      };
    case 'instructions':
      return {
        ...base,
        type,
        tab: tab(o, p),
        text: chars(o, 'text', p, 1, INSTRUCTIONS_CHARS),
        ...(has(o, 'notes') ? { notes: notesText(o, p) } : {}),
        ...(has(o, 'limits') ? { limits: limits(o['limits'], `${p}.limits`) } : {}),
      };
    case 'send_text':
      return {
        ...base,
        type,
        tab: tab(o, p),
        task: task(o, p),
        seq: int(o, 'seq', p, 1),
        text: chars(o, 'text', p, 1, SEND_TEXT_CHARS),
        ...(has(o, 'attachments') ? { attachments: attachments(o, p) } : {}),
        ...(has(o, 'chat') ? { chat: str(o, 'chat', p, 1, 64) } : {}),
      };
    case 'cards':
      return {
        ...base,
        type,
        tab: tab(o, p),
        task: task(o, p),
        cards: arr(o, 'cards', p, 0, LIMITS.cardsMax).map((c, i) => card(c, `$.cards[${i}]`)),
      };
    case 'approval': {
      const m = {
        ...base,
        type,
        tab: tab(o, p),
        task: task(o, p),
        calls: arr(o, 'calls', p, 1, LIMITS.callsMax).map((c, i) => callPreview(c, `$.calls[${i}]`)),
      };
      // Section 3, "Frame size": `part` and `parts` come together, or not at all.
      if (!has(o, 'part') && !has(o, 'parts')) return m;
      const parts = int(o, 'parts', p, 2);
      if (parts > LIMITS.callsMax) fail('$.parts', `must be at most ${LIMITS.callsMax}`);
      const part = int(o, 'part', p, 1);
      if (part > parts) fail('$.part', 'must be at most parts');
      return { ...m, part, parts };
    }
    case 'task_state': {
      const reason = has(o, 'reason') ? chars(o, 'reason', p, 0, NOTE_CHARS) : undefined;
      const m = { ...base, type, tab: tab(o, p), task: task(o, p), state: oneOf(o, 'state', p, TASK_STATES) };
      let activity: TaskStateMsg['activity'];
      if (has(o, 'activity')) {
        const at = `${p}.activity`;
        const a = obj(o['activity'], at);
        activity = { kind: oneOf(a, 'kind', at, ENGINE_ACTIVITY_KINDS), text: chars(a, 'text', at, 0, ACTIVITY_CHARS) };
        // A reason this version does not know is left out, not refused.
        if (has(a, 'why') && (ACTIVITY_WHYS as readonly unknown[]).includes(a['why'])) activity.why = a['why'] as ActivityWhy;
      }
      // A list this version cannot read is left out; the state still counts.
      const todo = has(o, 'todo') ? readableTodo(o['todo'], `${p}.todo`) : {};
      return { ...m, ...(reason === undefined ? {} : { reason }), ...(o['by_user'] === true ? { by_user: true } : {}), ...(activity === undefined ? {} : { activity }), ...todo };
    }
    case 'undo_report': {
      const m = {
        ...base,
        type,
        re: requireRe(re),
        task: task(o, p),
        restored: int(o, 'restored', p, 0),
        failed: arr(o, 'failed', p, 0, UNDO_FAILURES_MAX).map((f, i) => undoFailure(f, `$.failed[${i}]`)),
      };
      // `more_failed` is absent when every failed step is listed, so it is never 0.
      return has(o, 'more_failed') ? { ...m, more_failed: int(o, 'more_failed', p, 1) } : m;
    }
    case 'attachment_part': {
      const data = str(o, 'data', p, 0, ATTACHMENT_PART_CHARS);
      if (!STD_BASE64.test(data)) fail(`${p}.data`, 'must be standard base64 with padding');
      const offset = intUpTo(o, 'offset', p, 0, ATTACHMENT_BYTES_MAX);
      if (offset % ATTACHMENT_PART_BYTES !== 0) fail(`${p}.offset`, `must be a multiple of ${ATTACHMENT_PART_BYTES}`);
      return { ...base, type, re: requireRe(re), task: task(o, p), attachment: attachmentId(o, p), offset, data, last: bool(o, 'last', p) };
    }
    case 'settings':
      return { ...base, type, long_results_as_file: bool(o, 'long_results_as_file', p), ai_attachments: bool(o, 'ai_attachments', p), ...(has(o, 'prompts') ? { prompts: prompts(o, p) } : {}), ...(has(o, 'language') ? { language: str(o, 'language', p, 2, 16) } : {}) };
    case 'processes':
      return {
        ...base,
        type,
        tab: tab(o, p),
        chat: chat(o, p),
        list: arr(o, 'list', p, 0, PROCESSES_MAX).map((e, i) => processEntry(e, `$.list[${i}]`)),
      };
    case 'pong':
      return { ...base, type, re: requireRe(re) };
    case 'error': {
      const m = { ...base, type, code: str(o, 'code', p, 1, LIMITS.codeMax), message: chars(o, 'message', p, 0, NOTE_CHARS) };
      // `cause` belongs to `pairing_closed`, at most 32 characters; on any other code it is ignored, unread.
      // A value this version does not know is kept and worded as unknown.
      if (m.code !== 'pairing_closed' || !has(o, 'cause')) return m;
      return { ...m, cause: chars(o, 'cause', p, 1, CAUSE_CHARS) };
    }
    case 'synced':
      return { ...base, type, tasks: int(o, 'tasks', p, 0) };
    case 'mode':
      return { ...base, type, mode: oneOf(o, 'mode', p, APPROVAL_MODES) };
    case 'probe':
      return { ...base, type, tab: tab(o, p), ...(has(o, 'trace') ? { trace: bool(o, 'trace', p) } : {}) };
    case 'say':
      return {
        ...base,
        type,
        tab: tab(o, p),
        text: chars(o, 'text', p, 1, SAY_CHARS),
        ...(has(o, 'chat') ? { chat: str(o, 'chat', p, 1, 64) } : {}),
        ...(has(o, 'now') && bool(o, 'now', p) ? { now: true } : {}),
      };
    case 'set_page_mode':
      return {
        ...base,
        type,
        tab: tab(o, p),
        mode: oneOf(o, 'mode', p, SITE_MODES),
        ...(has(o, 'any_chat') && bool(o, 'any_chat', p) ? { any_chat: true } : {}),
      };
    default:
      fail('$.type', `unknown engine message type ${JSON.stringify(type.slice(0, 64))}`);
  }
}

function buildExtension(o: Obj): ExtensionMessage {
  const { type, id, re } = envelope(o);
  const p = '$';
  const base = re === undefined ? { v: PROTOCOL_VERSION, id } : { v: PROTOCOL_VERSION, id, re };
  switch (type) {
    case 'pair':
      return { ...base, type, nonce: b64(o, 'nonce', p) };
    case 'pair_share':
      return { ...base, type, share: b64(o, 'share', p) };
    case 'pair_confirm':
      return { ...base, type, confirm: tag(o, 'confirm', p) };
    case 'hello':
      // Nothing about the browser here: it goes in `client_info`, once the engine has proven itself.
      return { ...base, type, nonce: b64(o, 'nonce', p), ext_version: str(o, 'ext_version', p, 0, 128), ...(has(o, 'say_now') && bool(o, 'say_now', p) ? { say_now: true } : {}) };
    case 'client_info':
      return {
        ...base,
        type,
        browser: plainName(chars(o, 'browser', p, 1, CLIENT_BROWSER_CHARS), `${p}.browser`, true),
        ...(has(o, 'browser_version') ? { browser_version: plainName(chars(o, 'browser_version', p, 0, CLIENT_VERSION_CHARS), `${p}.browser_version`, false) } : {}),
        ...(has(o, 'platform') ? { platform: plainName(chars(o, 'platform', p, 0, CLIENT_PLATFORM_CHARS), `${p}.platform`, false) } : {}),
      };
    case 'probe_result': {
      const provider = str(o, 'provider', p, 1, 32);
      if (!PROVIDER_ID_PATTERN.test(provider)) fail(`${p}.provider`, 'must be 1 to 32 of a-z 0-9 -');
      const checks = arr(o, 'checks', p, 0, PROBE_CHECKS_MAX).map((c, i) => {
        const at = `$.checks[${i}]`;
        const x = obj(c, at);
        // Counts only: a check with any other field is refused as a whole.
        if (Object.keys(x).some((k) => k !== 'name' && k !== 'found')) fail(at, 'must have only name and found');
        return { name: oneOf(x, 'name', at, PROBE_CHECK_NAMES), found: intUpTo(x, 'found', at, 0, PROBE_FOUND_MAX) };
      });
      const trace = has(o, 'trace')
        ? arr(o, 'trace', p, 0, PROBE_TRACE_MAX).map((e, i) => {
            const at = `$.trace[${i}]`;
            const x = obj(e, at);
            // Fixed words and numbers only: an entry with any other field, or any other character, is refused as a whole.
            if (Object.keys(x).some((k) => k !== 'at' && k !== 'text')) fail(at, 'must have only at and text');
            const text = str(x, 'text', at, 1, 160);
            if (!PROBE_TRACE_TEXT_PATTERN.test(text)) fail(`${at}.text`, 'must be 1 to 160 of a-z 0-9 space _ : + - = > < . , ( ) / #');
            return { at: intUpTo(x, 'at', at, 0, Number.MAX_SAFE_INTEGER), text };
          })
        : undefined;
      return {
        ...base,
        type,
        re: requireRe(re),
        tab: tab(o, p),
        provider,
        ok: bool(o, 'ok', p),
        checks,
        busy: bool(o, 'busy', p),
        composer_chars: intUpTo(o, 'composer_chars', p, 0, PROBE_COMPOSER_CHARS_MAX),
        ...(trace !== undefined ? { trace } : {}),
      };
    }
    case 'prove':
      return { ...base, type, proof: b64(o, 'proof', p) };
    case 'chat_ready': {
      const provider = str(o, 'provider', p, 1, 32);
      if (!PROVIDER_ID_PATTERN.test(provider)) fail(`${p}.provider`, 'must be 1 to 32 of a-z 0-9 -');
      return {
        ...base,
        type,
        tab: tab(o, p),
        provider,
        chat: chat(o, p),
        state: oneOf(o, 'state', p, ADAPTER_STATES),
        ...(has(o, 'provider_name') ? { provider_name: chars(o, 'provider_name', p, 1, PROVIDER_NAME_CHARS) } : {}),
        ...(has(o, 'title') ? { title: chars(o, 'title', p, 0, CHAT_TITLE_CHARS) } : {}),
        ...(has(o, 'can_attach') ? { can_attach: bool(o, 'can_attach', p) } : {}),
        ...(has(o, 'no_id') ? { no_id: bool(o, 'no_id', p) } : {}),
      };
    }
    case 'chat_title':
      return { ...base, type, tab: tab(o, p), chat: chat(o, p), title: chars(o, 'title', p, 0, CHAT_TITLE_CHARS) };
    case 'chat_closed':
      return { ...base, type, tab: tab(o, p) };
    case 'chat_page':
      return {
        ...base,
        type,
        tab: tab(o, p),
        chat: chat(o, p),
        hidden: bool(o, 'hidden', p),
        ...(has(o, 'mode') ? { mode: oneOf(o, 'mode', p, SITE_MODES) } : {}),
        ...(has(o, 'model') ? { model: chars(o, 'model', p, 1, CHAT_MODEL_CHARS) } : {}),
      };
    case 'sites': {
      const sites = arr(o, 'sites', p, 0, SITES_MAX).map((e, i) => {
        const at = `$.sites[${i}]`;
        const x = obj(e, at);
        const id = str(x, 'id', at, 1, 32);
        if (!PROVIDER_ID_PATTERN.test(id)) fail(`${at}.id`, 'must be 1 to 32 of a-z 0-9 -');
        const origins = arr(x, 'origins', at, 1, SITE_ORIGINS_MAX).map((v, k) => {
          if (typeof v !== 'string' || !siteOriginOk(v)) fail(`${at}.origins[${k}]`, 'must be https://host, in lower case');
          return v;
        });
        const new_chat_url = str(x, 'new_chat_url', at, 1, SITE_URL_CHARS);
        if (!newChatUrlOk(new_chat_url, origins)) fail(`${at}.new_chat_url`, "must be an address on one of the site's own https origins");
        return { id, name: chars(x, 'name', at, 1, PROVIDER_NAME_CHARS), origins, new_chat_url };
      });
      return { ...base, type, sites };
    }
    case 'page_mode_result': {
      const error = has(o, 'error') ? chars(o, 'error', p, 0, PAGE_MODE_ERROR_CHARS) : undefined;
      return {
        ...base,
        type,
        re: requireRe(re),
        ok: bool(o, 'ok', p),
        ...(has(o, 'mode') ? { mode: oneOf(o, 'mode', p, SITE_MODES) } : {}),
        ...(error !== undefined ? { error } : {}),
      };
    }
    case 'user_message':
      return { ...base, type, tab: tab(o, p), text: str(o, 'text', p, 0, LIMITS.longTextMax) };
    case 'assistant_done': {
      const m = { ...base, type, tab: tab(o, p), chat: chat(o, p), turn: int(o, 'turn', p, 1), complete: bool(o, 'complete', p) };
      // Exactly one of `text` and `oversize`.
      if (has(o, 'text') === has(o, 'oversize')) fail(p, 'must have exactly one of text and oversize');
      if (has(o, 'text')) return { ...m, text: str(o, 'text', p, 0, LIMITS.longTextMax) };
      const at = `${p}.oversize`;
      const over = obj(o['oversize'], at);
      return { ...m, oversize: { chars: int(over, 'chars', at, 0), limit: int(over, 'limit', at, 0) } };
    }
    case 'delivery': {
      const error = optStr(o, 'error', p, LIMITS.shortTextMax);
      const m = { ...base, type, re: requireRe(re), ok: bool(o, 'ok', p) };
      return error === undefined ? m : { ...m, error };
    }
    case 'decision': {
      const calls = arr(o, 'calls', p, 1, LIMITS.callsMax).map((c, i) => {
        const at = `$.calls[${i}]`;
        const x = obj(c, at);
        return { call_id: str(x, 'call_id', at, 1, LIMITS.shortTextMax), preview: b64(x, 'preview', at) };
      });
      if (new Set(calls.map((c) => c.call_id)).size !== calls.length) fail('$.calls', 'must not list a call twice');
      return { ...base, type, task: task(o, p), calls, allow: bool(o, 'allow', p), remember: oneOf(o, 'remember', p, REMEMBER) };
    }
    case 'stop':
    case 'resume':
      return { ...base, type, task: task(o, p) };
    case 'stop_process':
      return { ...base, type, tab: tab(o, p), process: chars(o, 'process', p, 1, PROCESS_ID_CHARS) };
    case 'stop_call':
      return { ...base, type, task: task(o, p), call_id: chars(o, 'call_id', p, 1, CALL_ID_CHARS) };
    case 'undo':
      return has(o, 'step')
        ? { ...base, type, task: task(o, p), step: int(o, 'step', p, 0) }
        : { ...base, type, task: task(o, p) };
    case 'ping':
      return { ...base, type };
    case 'set_mode':
      return { ...base, type, mode: oneOf(o, 'mode', p, APPROVAL_MODES) };
    case 'get_attachment': {
      const offset = intUpTo(o, 'offset', p, 0, ATTACHMENT_BYTES_MAX);
      if (offset % ATTACHMENT_PART_BYTES !== 0) fail(`${p}.offset`, `must be a multiple of ${ATTACHMENT_PART_BYTES}`);
      return { ...base, type, task: task(o, p), attachment: attachmentId(o, p), offset };
    }
    default:
      fail('$.type', `unknown extension message type ${JSON.stringify(type.slice(0, 64))}`);
  }
}

function decode(raw: unknown): Obj {
  if (typeof raw !== 'string') fail('$', 'frame must be text');
  // A UTF-16 length over the limit is always over the byte limit as well.
  if (raw.length > MAX_FRAME_BYTES || utf8Length(raw) > MAX_FRAME_BYTES) {
    fail('$', `frame is larger than ${MAX_FRAME_BYTES} bytes`);
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    fail('$', 'frame is not valid JSON');
  }
  return obj(parsed, '$');
}

/** Byte length of a string in UTF-8, without allocating an encoded copy. */
export function utf8Length(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c < 0x80) n += 1;
    else if (c < 0x800) n += 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      const d = s.charCodeAt(i + 1);
      if (d >= 0xdc00 && d <= 0xdfff) {
        n += 4;
        i++;
      } else n += 3;
    } else n += 3;
  }
  return n;
}

function wrap<T>(fn: () => T): Result<T> {
  try {
    return { ok: true, value: fn() };
  } catch (e) {
    if (e instanceof Invalid) return { ok: false, error: e.message };
    throw e;
  }
}

/**
 * True when a frame is the `bad_version` answer of an engine that speaks
 * another version: such an answer carries that engine's own `v`, so it never
 * passes the validator, and is recognised by its type and code alone.
 */
export function isBadVersionAnswer(raw: unknown): boolean {
  if (typeof raw !== 'string' || raw.length > 64 * 1024) return false;
  try {
    const v: unknown = JSON.parse(raw);
    return isObject(v) && own(v, 'type') === 'error' && own(v, 'code') === 'bad_version';
  } catch {
    return false;
  }
}

/** Validates one raw frame from the engine. */
export function parseEngineMessage(raw: unknown): Result<EngineMessage> {
  return wrap(() => buildEngine(decode(raw)));
}

/** Validates an already decoded value as an engine message. */
export function validateEngineMessage(value: unknown): Result<EngineMessage> {
  return wrap(() => buildEngine(obj(value, '$')));
}

/** Validates one raw frame as an extension message (used by tests and the fake engine). */
export function parseExtensionMessage(raw: unknown): Result<ExtensionMessage> {
  return wrap(() => buildExtension(decode(raw)));
}

/** Validates an already decoded value as an extension message. */
export function validateExtensionMessage(value: unknown): Result<ExtensionMessage> {
  return wrap(() => buildExtension(obj(value, '$')));
}

const ENGINE_TYPES = new Set([
  'pair_challenge',
  'pair_reply',
  'paired',
  'challenge',
  'welcome',
  'instructions',
  'send_text',
  'cards',
  'approval',
  'task_state',
  'synced',
  'undo_report',
  'mode',
  'processes',
  'attachment_part',
  'settings',
  'probe',
  'set_page_mode',
  'say',
  'pong',
  'error',
]);

/** Validates a message of either direction, chosen by its `type`. */
export function validateWireMessage(
  value: unknown,
): Result<{ direction: 'engine'; message: EngineMessage } | { direction: 'extension'; message: ExtensionMessage }> {
  const type = isObject(value) ? own(value, 'type') : undefined;
  if (typeof type === 'string' && ENGINE_TYPES.has(type)) {
    const r = validateEngineMessage(value);
    return r.ok ? { ok: true, value: { direction: 'engine', message: r.value } } : r;
  }
  const r = validateExtensionMessage(value);
  return r.ok ? { ok: true, value: { direction: 'extension', message: r.value } } : r;
}
