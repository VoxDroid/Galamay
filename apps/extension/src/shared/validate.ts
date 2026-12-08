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
  CARD_STATUSES,
  CHAT_ID_PATTERN,
  DETAIL_KINDS,
  EFFECT_OPS,
  TWO_PATH_OPS,
  MAX_FRAME_BYTES,
  PROTOCOL_VERSION,
  REMEMBER,
  RISKS,
  TASK_STATES,
  type Card,
  type CardDetail,
  type CallPreview,
  type Effect,
  type EffectOp,
  type TwoPathOp,
  type EngineMessage,
  type ExtensionMessage,
  type UndoFailure,
} from './protocol.ts';

export type Result<T> = { ok: true; value: T } | { ok: false; error: string };

/** Limits beyond the spec that keep a hostile engine from exhausting memory. */
export const LIMITS = Object.freeze({
  idMax: 64,
  taskMax: 256,
  shortTextMax: 4096,
  longTextMax: MAX_FRAME_BYTES,
  cardsMax: 1000,
  callsMax: 50,
  effectsMax: 10_000,
  itemsMax: 10_000,
  pathMax: 32_768,
  undoFailuresMax: 10_000,
  codeMax: 64,
});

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
  const text = optStr(o, 'text', path, LIMITS.longTextMax);
  if (text !== undefined) d.text = text;
  if (has(o, 'items')) {
    d.items = arr(o, 'items', path, 0, LIMITS.itemsMax).map((item, i) => {
      if (typeof item !== 'string') fail(`${path}.items[${i}]`, 'must be a string');
      return item;
    });
  }
  return d;
}

function card(v: unknown, path: string): Card {
  const o = obj(v, path);
  const c: Card = {
    id: str(o, 'id', path, 1, LIMITS.shortTextMax),
    call_id: str(o, 'call_id', path, 1, LIMITS.shortTextMax),
    tool: str(o, 'tool', path, 1, LIMITS.shortTextMax),
    summary: str(o, 'summary', path, 0, LIMITS.longTextMax),
    status: oneOf(o, 'status', path, CARD_STATUSES),
    reversible: bool(o, 'reversible', path),
  };
  if (has(o, 'detail')) c.detail = detail(o['detail'], `${path}.detail`);
  const raw = optStr(o, 'raw', path, LIMITS.longTextMax);
  if (raw !== undefined) c.raw = raw;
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
  const p = (key: string): string => str(o, key, path, 1, LIMITS.pathMax);
  if (twoPath) return { op: op as TwoPathOp, from: p('from'), to: p('to') };
  return { op: op as Exclude<EffectOp, TwoPathOp>, path: p('path') };
}

function callPreview(v: unknown, path: string): CallPreview {
  const o = obj(v, path);
  return {
    call_id: str(o, 'call_id', path, 1, LIMITS.shortTextMax),
    tool: str(o, 'tool', path, 1, LIMITS.shortTextMax),
    summary: str(o, 'summary', path, 0, LIMITS.longTextMax),
    risk: oneOf(o, 'risk', path, RISKS),
    reversible: bool(o, 'reversible', path),
    reason: str(o, 'reason', path, 0, LIMITS.longTextMax),
    effects: arr(o, 'effects', path, 0, LIMITS.effectsMax).map((e, i) => effect(e, `${path}.effects[${i}]`)),
  };
}

function undoFailure(v: unknown, path: string): UndoFailure {
  const o = obj(v, path);
  return {
    step: int(o, 'step', path, 0),
    path: str(o, 'path', path, 0, LIMITS.shortTextMax * 8),
    reason: str(o, 'reason', path, 0, LIMITS.longTextMax),
  };
}

/** Checks the envelope shared by every message and returns its parts. */
function envelope(o: Obj): { type: string; id: string; re?: string } {
  const v = own(o, 'v');
  if (v !== PROTOCOL_VERSION) fail('$.v', `must be ${PROTOCOL_VERSION}`);
  const type = str(o, 'type', '$', 1, 64);
  const id = str(o, 'id', '$', 1, LIMITS.idMax);
  const re = has(o, 're') ? str(o, 're', '$', 1, LIMITS.idMax) : undefined;
  return re === undefined ? { type, id } : { type, id, re };
}

function requireRe(re: string | undefined): string {
  if (re === undefined) fail('$.re', 'is required');
  return re;
}

function buildEngine(o: Obj): EngineMessage {
  const { type, id, re } = envelope(o);
  const p = '$';
  const base = re === undefined ? { v: 1 as const, id } : { v: 1 as const, id, re };
  switch (type) {
    case 'paired':
      return { ...base, type, re: requireRe(re), token: str(o, 'token', p, 1, 512) };
    case 'welcome':
      return { ...base, type, re: requireRe(re), app_version: str(o, 'app_version', p, 0, 128) };
    case 'instructions':
      return { ...base, type, tab: tab(o, p), text: str(o, 'text', p, 1, LIMITS.longTextMax) };
    case 'send_text':
      return {
        ...base,
        type,
        tab: tab(o, p),
        task: task(o, p),
        seq: int(o, 'seq', p, 1),
        text: str(o, 'text', p, 1, LIMITS.longTextMax),
      };
    case 'cards':
      return {
        ...base,
        type,
        tab: tab(o, p),
        task: task(o, p),
        cards: arr(o, 'cards', p, 0, LIMITS.cardsMax).map((c, i) => card(c, `$.cards[${i}]`)),
      };
    case 'approval':
      return {
        ...base,
        type,
        tab: tab(o, p),
        task: task(o, p),
        calls: arr(o, 'calls', p, 1, LIMITS.callsMax).map((c, i) => callPreview(c, `$.calls[${i}]`)),
      };
    case 'task_state': {
      const reason = optStr(o, 'reason', p, LIMITS.longTextMax);
      const m = { ...base, type, tab: tab(o, p), task: task(o, p), state: oneOf(o, 'state', p, TASK_STATES) };
      return reason === undefined ? m : { ...m, reason };
    }
    case 'undo_report':
      return {
        ...base,
        type,
        re: requireRe(re),
        task: task(o, p),
        restored: int(o, 'restored', p, 0),
        failed: arr(o, 'failed', p, 0, LIMITS.undoFailuresMax).map((f, i) => undoFailure(f, `$.failed[${i}]`)),
      };
    case 'pong':
      return { ...base, type, re: requireRe(re) };
    case 'error':
      return {
        ...base,
        type,
        code: str(o, 'code', p, 1, LIMITS.codeMax),
        message: str(o, 'message', p, 0, LIMITS.shortTextMax * 4),
      };
    default:
      fail('$.type', `unknown engine message type ${JSON.stringify(type.slice(0, 64))}`);
  }
}

function buildExtension(o: Obj): ExtensionMessage {
  const { type, id, re } = envelope(o);
  const p = '$';
  const base = re === undefined ? { v: 1 as const, id } : { v: 1 as const, id, re };
  switch (type) {
    case 'pair':
      return { ...base, type, code: str(o, 'code', p, 1, 64) };
    case 'hello':
      return { ...base, type, token: str(o, 'token', p, 1, 512), ext_version: str(o, 'ext_version', p, 0, 128) };
    case 'chat_ready':
      return {
        ...base,
        type,
        tab: tab(o, p),
        provider: str(o, 'provider', p, 1, 64),
        chat: chat(o, p),
        state: oneOf(o, 'state', p, ADAPTER_STATES),
      };
    case 'chat_closed':
      return { ...base, type, tab: tab(o, p) };
    case 'user_message':
      return { ...base, type, tab: tab(o, p), text: str(o, 'text', p, 0, LIMITS.longTextMax) };
    case 'assistant_done':
      return {
        ...base,
        type,
        tab: tab(o, p),
        chat: chat(o, p),
        turn: int(o, 'turn', p, 1),
        text: str(o, 'text', p, 0, LIMITS.longTextMax),
        complete: bool(o, 'complete', p),
      };
    case 'delivery': {
      const error = optStr(o, 'error', p, LIMITS.shortTextMax);
      const m = { ...base, type, re: requireRe(re), ok: bool(o, 'ok', p) };
      return error === undefined ? m : { ...m, error };
    }
    case 'decision':
      return {
        ...base,
        type,
        task: task(o, p),
        call_ids: arr(o, 'call_ids', p, 1, LIMITS.callsMax).map((c, i) => {
          if (typeof c !== 'string' || c.length === 0 || c.length > LIMITS.shortTextMax) {
            fail(`$.call_ids[${i}]`, 'must be a non-empty string');
          }
          return c;
        }),
        allow: bool(o, 'allow', p),
        remember: oneOf(o, 'remember', p, REMEMBER),
      };
    case 'stop':
      return { ...base, type, task: task(o, p) };
    case 'undo':
      return has(o, 'step')
        ? { ...base, type, task: task(o, p), step: int(o, 'step', p, 0) }
        : { ...base, type, task: task(o, p) };
    case 'ping':
      return { ...base, type };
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
  'paired',
  'welcome',
  'instructions',
  'send_text',
  'cards',
  'approval',
  'task_state',
  'undo_report',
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
