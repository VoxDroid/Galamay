import { describe, expect, it } from 'vitest';
import {
  LIMITS,
  parseEngineMessage,
  parseExtensionMessage,
  utf8Length,
  validateWireMessage,
} from '../../src/shared/validate.ts';
import { MAX_FRAME_BYTES } from '../../src/shared/protocol.ts';

const frame = (o: unknown): string => JSON.stringify(o);
const env = (type: string, extra: Record<string, unknown> = {}): Record<string, unknown> => ({ v: 1, type, id: 'm1', ...extra });

const card = {
  id: 't1:c1',
  call_id: 'c1',
  tool: 'fs.move',
  summary: 'Move 214 files into ~/Downloads/Images',
  status: 'running',
  reversible: true,
  detail: { kind: 'list', text: 'files', items: ['a.png', 'b.png'] },
  raw: '{"id":"c1"}',
};

const call = {
  call_id: 'c1',
  tool: 'fs.move',
  summary: 'Move report.pdf',
  risk: 'write',
  reversible: true,
  reason: 'Writes inside Documents',
  effects: [{ op: 'move', from: 'C:/a', to: 'C:/b' }],
};

/** One valid example per engine message type. */
const GOOD_ENGINE: Record<string, Record<string, unknown>> = {
  paired: env('paired', { re: 'x1', token: 'tok_abc' }),
  welcome: env('welcome', { re: 'x2', app_version: '1.2.3' }),
  instructions: env('instructions', { tab: 12, text: '[galamay instructions]\n…\n[/galamay instructions]' }),
  send_text: env('send_text', { tab: 12, task: 't1', seq: 1, text: '[galamay results]\n…' }),
  cards: env('cards', { tab: 12, task: 't1', cards: [card] }),
  approval: env('approval', { tab: 12, task: 't1', calls: [call] }),
  task_state: env('task_state', { tab: 12, task: 't1', state: 'paused', reason: 'Captcha' }),
  undo_report: env('undo_report', { re: 'x9', task: 't1', restored: 3, failed: [{ step: 2, path: 'C:/x', reason: 'changed' }] }),
  pong: env('pong', { re: 'x3' }),
  error: env('error', { re: 'x4', code: 'bad_message', message: 'missing tab' }),
};

/** For each engine type: ways to break it, each of which must be rejected. */
const BAD_ENGINE: Record<string, Array<[string, Record<string, unknown>]>> = {
  paired: [
    ['no re', { re: undefined }],
    ['token not a string', { token: 5 }],
    ['empty token', { token: '' }],
  ],
  welcome: [
    ['no re', { re: undefined }],
    ['app_version wrong type', { app_version: 1 }],
  ],
  instructions: [
    ['tab as string', { tab: '12' }],
    ['negative tab', { tab: -1 }],
    ['fractional tab', { tab: 1.5 }],
    ['no text', { text: undefined }],
    ['empty text', { text: '' }],
  ],
  send_text: [
    ['no task', { task: undefined }],
    ['task wrong type', { task: 7 }],
    ['text wrong type', { text: ['a'] }],
    ['no seq', { seq: undefined }],
    ['seq zero', { seq: 0 }],
    ['seq fractional', { seq: 1.5 }],
    ['seq as string', { seq: '1' }],
  ],
  cards: [
    ['cards not array', { cards: {} }],
    ['card status unknown', { cards: [{ ...card, status: 'exploded' }] }],
    ['card without id', { cards: [{ ...card, id: undefined }] }],
    ['card reversible as string', { cards: [{ ...card, reversible: 'yes' }] }],
    ['detail kind unknown', { cards: [{ ...card, detail: { kind: 'html', text: '<b>' } }] }],
    ['detail items not strings', { cards: [{ ...card, detail: { kind: 'list', items: [1, 2] } }] }],
    ['too many cards', { cards: Array.from({ length: LIMITS.cardsMax + 1 }, (_, i) => ({ ...card, id: `c${i}` })) }],
  ],
  approval: [
    ['no calls', { calls: [] }],
    ['risk unknown', { calls: [{ ...call, risk: 'nuke' }] }],
    ['effects missing', { calls: [{ ...call, effects: undefined }] }],
    ['effect without op', { calls: [{ ...call, effects: [{ from: 'a' }] }] }],
    ['call is a string', { calls: ['c1'] }],
    ['more than 50 calls', { calls: Array.from({ length: 51 }, (_, i) => ({ ...call, call_id: `c${i}` })) }],
  ],
  task_state: [
    ['state unknown', { state: 'sleeping' }],
    ['reason wrong type', { reason: 42 }],
  ],
  undo_report: [
    ['restored negative', { restored: -1 }],
    ['failed not array', { failed: 'none' }],
    ['failure without step', { failed: [{ path: 'C:/x', reason: 'r' }] }],
    ['no re', { re: undefined }],
  ],
  pong: [['no re', { re: undefined }]],
  error: [
    ['no code', { code: undefined }],
    ['message wrong type', { message: null }],
  ],
};

describe('parseEngineMessage', () => {
  for (const [type, msg] of Object.entries(GOOD_ENGINE)) {
    it(`accepts a valid ${type}`, () => {
      const r = parseEngineMessage(frame(msg));
      expect(r.ok, r.ok ? '' : r.error).toBe(true);
      if (r.ok) expect(r.value.type).toBe(type);
    });

    for (const [why, change] of BAD_ENGINE[type] ?? []) {
      it(`rejects ${type}: ${why}`, () => {
        const r = parseEngineMessage(frame({ ...msg, ...change }));
        expect(r.ok).toBe(false);
      });
    }

    it(`rejects ${type} with the wrong version`, () => {
      expect(parseEngineMessage(frame({ ...msg, v: 2 })).ok).toBe(false);
      expect(parseEngineMessage(frame({ ...msg, v: '1' })).ok).toBe(false);
    });

    it(`rejects ${type} with a bad id`, () => {
      expect(parseEngineMessage(frame({ ...msg, id: '' })).ok).toBe(false);
      expect(parseEngineMessage(frame({ ...msg, id: 'x'.repeat(65) })).ok).toBe(false);
      expect(parseEngineMessage(frame({ ...msg, id: 3 })).ok).toBe(false);
    });
  }

  it('has a bad-message case for every engine type', () => {
    for (const type of Object.keys(GOOD_ENGINE)) expect(BAD_ENGINE[type]?.length ?? 0).toBeGreaterThan(0);
  });

  it('rejects unknown types, extension-only types and non-objects', () => {
    expect(parseEngineMessage(frame(env('launch_missiles'))).ok).toBe(false);
    expect(parseEngineMessage(frame(env('hello', { token: 't', ext_version: '1' }))).ok).toBe(false);
    for (const v of ['null', '[]', '"x"', '42', 'true']) expect(parseEngineMessage(v).ok).toBe(false);
  });

  it('rejects frames that are not text, not JSON, or too large', () => {
    expect(parseEngineMessage(new ArrayBuffer(4)).ok).toBe(false);
    expect(parseEngineMessage(new Uint8Array([123, 125])).ok).toBe(false);
    expect(parseEngineMessage('{"v":1,').ok).toBe(false);
    expect(parseEngineMessage('').ok).toBe(false);
    const big = frame({ ...GOOD_ENGINE['send_text'], text: 'a'.repeat(MAX_FRAME_BYTES) });
    const r = parseEngineMessage(big);
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error).toMatch(/larger than/);
  });

  it('counts the frame limit in UTF-8 bytes, not characters', () => {
    // 400k three-byte characters: under 1 MiB characters, over 1 MiB bytes.
    const text = '€'.repeat(400_000);
    expect(text.length).toBeLessThan(MAX_FRAME_BYTES);
    const r = parseEngineMessage(frame({ ...GOOD_ENGINE['send_text'], text }));
    expect(r.ok).toBe(false);
  });

  it('ignores unknown extra fields and copies only known ones', () => {
    const r = parseEngineMessage(
      '{"v":1,"type":"send_text","id":"a","tab":1,"task":"t","seq":3,"text":"[galamay] hi","extra":{"x":1},"__proto__":{"polluted":true}}',
    );
    expect(r.ok).toBe(true);
    if (!r.ok) return;
    expect(Object.keys(r.value).sort()).toEqual(['id', 'seq', 'tab', 'task', 'text', 'type', 'v']);
    expect(({} as Record<string, unknown>)['polluted']).toBeUndefined();
    expect(Object.getPrototypeOf(r.value)).toBe(Object.prototype);
  });

  const withEffects = (effects: unknown[]): string => frame(env('approval', { tab: 1, task: 't', calls: [{ ...call, effects }] }));

  it('accepts every effect op with the fields of its shape', () => {
    const effects = [
      ...['list', 'stat', 'read', 'mkdir', 'write', 'overwrite', 'delete'].map((op) => ({ op, path: `C:/${op}` })),
      { op: 'copy', from: 'C:/a', to: 'C:/b' },
      { op: 'move', from: 'C:/c', to: 'C:/d' },
    ];
    const r = parseEngineMessage(withEffects(effects));
    expect(r.ok, r.ok ? '' : r.error).toBe(true);
    if (r.ok && r.value.type === 'approval') expect(r.value.calls[0]?.effects).toEqual(effects);
  });

  it.each([
    ['an unknown op', { op: 'chmod', path: 'C:/a' }],
    ['move with path', { op: 'move', path: 'C:/a' }],
    ['copy without to', { op: 'copy', from: 'C:/a' }],
    ['delete with from and to', { op: 'delete', from: 'C:/a', to: 'C:/b' }],
    ['write with path and an extra field', { op: 'write', path: 'C:/a', bytes: 12 }],
    ['read with an empty path', { op: 'read', path: '' }],
    ['mkdir with a path that is not a string', { op: 'mkdir', path: ['C:/a'] }],
    ['move with from and to and path', { op: 'move', from: 'C:/a', to: 'C:/b', path: 'C:/c' }],
  ])('rejects an effect: %s', (_why, e) => {
    expect(parseEngineMessage(withEffects([e])).ok).toBe(false);
  });

  it('accepts optional fields when absent', () => {
    const r = parseEngineMessage(frame(env('task_state', { tab: 1, task: 't', state: 'done' })));
    expect(r.ok).toBe(true);
    const c = parseEngineMessage(frame(env('cards', { tab: 1, task: 't', cards: [{ ...card, detail: undefined, raw: undefined }] })));
    expect(c.ok).toBe(true);
    const e = parseEngineMessage(frame(env('error', { code: 'internal', message: 'boom' })));
    expect(e.ok).toBe(true);
  });
});

/** One valid example per extension message type. */
const GOOD_EXTENSION: Record<string, Record<string, unknown>> = {
  pair: env('pair', { code: '123456' }),
  hello: env('hello', { token: 'tok', ext_version: '0.1.0' }),
  chat_ready: env('chat_ready', { tab: 3, provider: 'mock', chat: 'c1-x_Y', state: 'ready' }),
  chat_closed: env('chat_closed', { tab: 3 }),
  user_message: env('user_message', { tab: 3, text: 'hi' }),
  assistant_done: env('assistant_done', { tab: 3, chat: 'c1-x_Y', turn: 1, text: 'done', complete: true }),
  delivery: env('delivery', { re: 'e4', ok: false, error: 'composer_not_empty' }),
  decision: env('decision', { task: 't1', call_ids: ['c1', 'c2'], allow: true, remember: 'task' }),
  stop: env('stop', { task: 't1' }),
  undo: env('undo', { task: 't1', step: 2 }),
  ping: env('ping'),
};

const BAD_EXTENSION: Record<string, Array<[string, Record<string, unknown>]>> = {
  pair: [['code wrong type', { code: 123456 }]],
  hello: [['no token', { token: undefined }]],
  chat_ready: [
    ['state unknown', { state: 'sleepy' }],
    ['no provider', { provider: undefined }],
    ['no chat', { chat: undefined }],
    ['empty chat', { chat: '' }],
    ['chat longer than 64', { chat: 'a'.repeat(65) }],
    ['chat with a slash', { chat: 'c/1' }],
    ['chat that is an address', { chat: 'https://chat.example/c/1' }],
    ['chat with a space', { chat: 'c 1' }],
  ],
  chat_closed: [['tab as string', { tab: 'x' }]],
  user_message: [['no text', { text: undefined }]],
  assistant_done: [
    ['turn zero', { turn: 0 }],
    ['complete wrong type', { complete: 'yes' }],
    ['no chat', { chat: undefined }],
    ['chat with a dot', { chat: 'c.1' }],
  ],
  delivery: [['no re', { re: undefined }], ['ok wrong type', { ok: 1 }]],
  decision: [['remember unknown', { remember: 'forever' }], ['empty call_ids', { call_ids: [] }]],
  stop: [['no task', { task: undefined }]],
  undo: [['step negative', { step: -1 }]],
  ping: [['bad version', { v: 0 }]],
};

describe('parseExtensionMessage', () => {
  for (const [type, msg] of Object.entries(GOOD_EXTENSION)) {
    it(`accepts a valid ${type}`, () => {
      const r = parseExtensionMessage(frame(msg));
      expect(r.ok, r.ok ? '' : r.error).toBe(true);
    });
    for (const [why, change] of BAD_EXTENSION[type] ?? []) {
      it(`rejects ${type}: ${why}`, () => {
        expect(parseExtensionMessage(frame({ ...msg, ...change })).ok).toBe(false);
      });
    }
  }
});

describe('validateWireMessage', () => {
  it('chooses the direction from the type', () => {
    const a = validateWireMessage(GOOD_ENGINE['cards']);
    const b = validateWireMessage(GOOD_EXTENSION['decision']);
    expect(a.ok && a.value.direction).toBe('engine');
    expect(b.ok && b.value.direction).toBe('extension');
    expect(validateWireMessage({ v: 1, type: 'nope', id: '1' }).ok).toBe(false);
  });
});

describe('utf8Length', () => {
  it('matches TextEncoder', () => {
    for (const s of ['', 'abc', 'é', '€', '\u{1F600}', 'a\u{1F600}b€', '\ud800', '\udc00x']) {
      expect(utf8Length(s)).toBe(new TextEncoder().encode(s).length);
    }
  });
});
