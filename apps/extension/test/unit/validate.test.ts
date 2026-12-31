import { describe, expect, it } from 'vitest';
import {
  parseEngineMessage,
  parseExtensionMessage,
  isBadVersionAnswer,
  utf8Length,
  validateWireMessage,
} from '../../src/shared/validate.ts';
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { MAX_FRAME_BYTES } from '../../src/shared/protocol.ts';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..', '..');

const frame = (o: unknown): string => JSON.stringify(o);
/** A 32-byte value in the wire form (43 base64url characters). */
const B64 = 'A'.repeat(43);
const B64B = `${'A'.repeat(42)}E`;
/** A 64-byte pairing tag in the wire form (86 base64url characters). */
const TAG = `${'A'.repeat(85)}Q`;
const env = (type: string, extra: Record<string, unknown> = {}): Record<string, unknown> => ({ v: 3, type, id: 'm1', ...extra });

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
  preview: B64,
};

const CONTENTS = { files: 214, folders: 3, bytes: 52_428_800, sample: ['a.txt', 'sub/b.txt'], more: 215, complete: false };

/** One valid example per engine message type. */
const GOOD_ENGINE: Record<string, Record<string, unknown>> = {
  pair_challenge: env('pair_challenge', { re: 'x0', nonce: B64 }),
  pair_reply: env('pair_reply', { re: 'x6', share: B64B }),
  paired: env('paired', { re: 'x1', confirm: TAG }),
  challenge: env('challenge', { re: 'x5', nonce: B64, proof: B64B }),
  welcome: env('welcome', { re: 'x2', app_version: '1.2.3', path_style: 'windows' }),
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
  pair_challenge: [
    ['no re', { re: undefined }],
    ['no nonce', { nonce: undefined }],
    ['short nonce', { nonce: 'A'.repeat(42) }],
    ['nonce with padding', { nonce: `${'A'.repeat(42)}=` }],
    ['nonce in another spelling', { nonce: `${'A'.repeat(42)}B` }],
  ],
  pair_reply: [
    ['no re', { re: undefined }],
    ['no share', { share: undefined }],
    ['share not a string', { share: 5 }],
    ['share of 64 bytes', { share: TAG }],
    ['share with padding', { share: `${'A'.repeat(42)}=` }],
    ['share in another spelling', { share: `${'A'.repeat(42)}B` }],
  ],
  paired: [
    ['no re', { re: undefined }],
    ['no confirm', { confirm: undefined }],
    ['confirm of 32 bytes', { confirm: B64 }],
    ['confirm too long', { confirm: `${TAG}A` }],
    ['confirm in another spelling', { confirm: `${'A'.repeat(85)}B` }],
    ['confirm in standard base64', { confirm: `${'A'.repeat(84)}+Q` }],
  ],
  challenge: [
    ['no re', { re: undefined }],
    ['no proof', { proof: undefined }],
    ['no nonce', { nonce: undefined }],
    ['long proof', { proof: 'A'.repeat(44) }],
  ],
  welcome: [
    ['no re', { re: undefined }],
    ['app_version wrong type', { app_version: 1 }],
    ['no path_style', { path_style: undefined }],
    ['path_style unknown', { path_style: 'dos' }],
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
  ],
  approval: [
    ['no calls', { calls: [] }],
    ['risk unknown', { calls: [{ ...call, risk: 'nuke' }] }],
    ['effects missing', { calls: [{ ...call, effects: undefined }] }],
    ['effect without op', { calls: [{ ...call, effects: [{ from: 'a' }] }] }],
    ['call is a string', { calls: ['c1'] }],
    ['more than 50 calls', { calls: Array.from({ length: 51 }, (_, i) => ({ ...call, call_id: `c${i}` })) }],
    ['call without preview', { calls: [{ ...call, preview: undefined }] }],
    ['preview not in the wire form', { calls: [{ ...call, preview: 'abc' }] }],
    ['contents with a negative count', { calls: [{ ...call, contents: { ...CONTENTS, files: -1 } }] }],
    ['contents without complete', { calls: [{ ...call, contents: { ...CONTENTS, complete: undefined } }] }],
    ['contents with 21 sample entries', { calls: [{ ...call, contents: { ...CONTENTS, sample: Array.from({ length: 21 }, (_, i) => `f${i}`) } }] }],
    ['contents with an empty sample entry', { calls: [{ ...call, contents: { ...CONTENTS, sample: [''] } }] }],
    ['contents sample not strings', { calls: [{ ...call, contents: { ...CONTENTS, sample: [1] } }] }],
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
      expect(parseEngineMessage(frame({ ...msg, v: 1 })).ok).toBe(false);
      expect(parseEngineMessage(frame({ ...msg, v: 2 })).ok).toBe(false);
      expect(parseEngineMessage(frame({ ...msg, v: 4 })).ok).toBe(false);
      expect(parseEngineMessage(frame({ ...msg, v: '3' })).ok).toBe(false);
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
    expect(parseEngineMessage(frame(env('hello', { nonce: B64, ext_version: '1' }))).ok).toBe(false);
    expect(parseEngineMessage(frame(env('prove', { proof: B64 }))).ok).toBe(false);
    expect(parseEngineMessage(frame(env('pair_share', { share: B64 }))).ok).toBe(false);
    expect(parseEngineMessage(frame(env('pair_confirm', { confirm: TAG }))).ok).toBe(false);
    // The exchange of link version 2 is gone.
    expect(parseEngineMessage(frame(env('paired', { re: 'x', proof: B64, token: B64B }))).ok).toBe(false);
    for (const v of ['null', '[]', '"x"', '42', 'true']) expect(parseEngineMessage(v).ok).toBe(false);
  });

  it('rejects frames that are not text, not JSON, or too large', () => {
    expect(parseEngineMessage(new ArrayBuffer(4)).ok).toBe(false);
    expect(parseEngineMessage(new Uint8Array([123, 125])).ok).toBe(false);
    expect(parseEngineMessage('{"v":3,').ok).toBe(false);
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
      '{"v":3,"type":"send_text","id":"a","tab":1,"task":"t","seq":3,"text":"[galamay] hi","extra":{"x":1},"__proto__":{"polluted":true}}',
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
    // A preview has at most one effect: one op at a time.
    for (const e of effects) {
      const r = parseEngineMessage(withEffects([e]));
      expect(r.ok, r.ok ? '' : r.error).toBe(true);
      if (r.ok && r.value.type === 'approval') expect(r.value.calls[0]?.effects).toEqual([e]);
    }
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
  pair: env('pair', { nonce: B64 }),
  pair_share: env('pair_share', { share: B64B }),
  pair_confirm: env('pair_confirm', { confirm: TAG }),
  hello: env('hello', { nonce: B64, ext_version: '0.1.0' }),
  prove: env('prove', { proof: B64B }),
  chat_ready: env('chat_ready', { tab: 3, provider: 'mock', chat: 'c1-x_Y', state: 'ready' }),
  chat_closed: env('chat_closed', { tab: 3 }),
  user_message: env('user_message', { tab: 3, text: 'hi' }),
  assistant_done: env('assistant_done', { tab: 3, chat: 'c1-x_Y', turn: 1, text: 'done', complete: true }),
  delivery: env('delivery', { re: 'e4', ok: false, error: 'composer_not_empty' }),
  decision: env('decision', { task: 't1', calls: [{ call_id: 'c1', preview: B64 }, { call_id: 'c2', preview: B64B }], allow: true, remember: 'task' }),
  stop: env('stop', { task: 't1' }),
  undo: env('undo', { task: 't1', step: 2 }),
  ping: env('ping'),
};

const BAD_EXTENSION: Record<string, Array<[string, Record<string, unknown>]>> = {
  pair: [['no nonce', { nonce: undefined }], ['nonce wrong type', { nonce: 123456 }], ['nonce too short', { nonce: 'A'.repeat(42) }]],
  pair_share: [['no share', { share: undefined }], ['share in the wrong form', { share: '123456' }], ['share of 64 bytes', { share: TAG }]],
  pair_confirm: [['no confirm', { confirm: undefined }], ['confirm of 32 bytes', { confirm: B64 }], ['confirm with padding', { confirm: `${TAG}==` }]],
  hello: [['no nonce', { nonce: undefined }], ['nonce of the wrong length', { nonce: 'tok' }], ['no ext_version', { ext_version: undefined }]],
  prove: [['no proof', { proof: undefined }], ['proof with padding', { proof: `${'A'.repeat(42)}=` }]],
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
    ['neither text nor oversize', { text: undefined }],
    ['both text and oversize', { oversize: { chars: 200_000, limit: 170_000 } }],
    ['oversize without a limit', { text: undefined, oversize: { chars: 200_000 } }],
  ],
  delivery: [['no re', { re: undefined }], ['ok wrong type', { ok: 1 }]],
  decision: [
    ['remember unknown', { remember: 'forever' }],
    ['empty calls', { calls: [] }],
    ['the old call_ids', { calls: undefined, call_ids: ['c1'] }],
    ['call without preview', { calls: [{ call_id: 'c1' }] }],
    ['preview in the wrong form', { calls: [{ call_id: 'c1', preview: 'x' }] }],
    ['the same call twice', { calls: [{ call_id: 'c1', preview: B64 }, { call_id: 'c1', preview: B64 }] }],
  ],
  stop: [['no task', { task: undefined }]],
  undo: [['step negative', { step: -1 }]],
  ping: [['bad version', { v: 0 }], ['version 1', { v: 1 }], ['version 2', { v: 2 }]],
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
    expect(validateWireMessage({ v: 3, type: 'nope', id: '1' }).ok).toBe(false);
    const reply = validateWireMessage(GOOD_ENGINE['pair_reply']);
    const share = validateWireMessage(GOOD_EXTENSION['pair_share']);
    expect(reply.ok && reply.value.direction).toBe('engine');
    expect(share.ok && share.value.direction).toBe('extension');
  });

  it('agrees with every wire fixture of the protocol crate', () => {
    const dir = path.join(REPO, 'crates', 'galamay-protocol', 'fixtures', 'wire');
    const names = readdirSync(dir).filter((n) => n.endsWith('.json'));
    expect(names).toEqual(expect.arrayContaining(['pair_share.json', 'pair_reply.json', 'pair_confirm.json', 'paired.json', 'cards.json']));
    expect(names).not.toContain('pair_proof.json');
    for (const name of names) {
      const value: unknown = JSON.parse(readFileSync(path.join(dir, name), 'utf8'));
      const items = Array.isArray(value) ? value : [value];
      for (const item of items) {
        const r = validateWireMessage(item);
        expect(r.ok, `${name}: ${r.ok ? '' : r.error}`).toBe(true);
      }
    }
  });
});

describe('utf8Length', () => {
  it('matches TextEncoder', () => {
    for (const s of ['', 'abc', 'é', '€', '\u{1F600}', 'a\u{1F600}b€', '\ud800', '\udc00x']) {
      expect(utf8Length(s)).toBe(new TextEncoder().encode(s).length);
    }
  });
});

describe('version 3 details', () => {
  it('accepts an approval with folder contents and keeps them', () => {
    const r = parseEngineMessage(frame(env('approval', { tab: 1, task: 't', calls: [{ ...call, contents: CONTENTS }] })));
    expect(r.ok, r.ok ? '' : r.error).toBe(true);
    if (r.ok && r.value.type === 'approval') expect(r.value.calls[0]?.contents).toEqual(CONTENTS);
  });

  it('accepts an assistant_done that reports an oversize reply without its text', () => {
    const r = parseExtensionMessage(
      frame(env('assistant_done', { tab: 3, chat: 'c1', turn: 2, complete: true, oversize: { chars: 170_001, limit: 170_000 } })),
    );
    expect(r.ok, r.ok ? '' : r.error).toBe(true);
  });

  it('recognises a bad_version answer from either version', () => {
    expect(isBadVersionAnswer(frame({ v: 1, id: 'e1', type: 'error', code: 'bad_version', message: 'v must be 1' }))).toBe(true);
    expect(isBadVersionAnswer(frame({ v: 3, id: 'e1', type: 'error', code: 'bad_version', message: '' }))).toBe(true);
    expect(isBadVersionAnswer(frame({ v: 2, id: 'e1', type: 'error', code: 'bad_version', message: '' }))).toBe(true);
    expect(isBadVersionAnswer(frame({ v: 3, id: 'e1', type: 'error', code: 'unauthorized', message: '' }))).toBe(false);
    expect(isBadVersionAnswer('not json')).toBe(false);
  });

  it('knows the error codes of version 3', () => {
    for (const code of ['not_paired', 'preview_mismatch', 'unauthorized', 'bad_code', 'pairing_closed', 'busy']) {
      expect(parseEngineMessage(frame(env('error', { re: 'x', code, message: 'm' }))).ok).toBe(true);
    }
  });
});
describe('frame-size bounds (section 3)', () => {
  it('accepts approval parts and checks part and parts together', () => {
    const base = env('approval', { tab: 1, task: 't', calls: [call] });
    const ok = parseEngineMessage(frame({ ...base, part: 2, parts: 3 }));
    expect(ok.ok, ok.ok ? '' : ok.error).toBe(true);
    if (ok.ok && ok.value.type === 'approval') expect([ok.value.part, ok.value.parts]).toEqual([2, 3]);
    expect(parseEngineMessage(frame({ ...base, part: 50, parts: 50 })).ok).toBe(true);
    for (const bad of [{ part: 1 }, { parts: 2 }, { part: 1, parts: 1 }, { part: 0, parts: 2 }, { part: 3, parts: 2 }, { part: 1.5, parts: 2 }, { part: '1', parts: 2 }, { part: 1, parts: 51 }]) {
      expect(parseEngineMessage(frame({ ...base, ...bad })).ok, JSON.stringify(bad)).toBe(false);
    }
  });

  it('limits a tool name to 64 characters, counted as characters', () => {
    const approval = (tool: string): string => frame(env('approval', { tab: 1, task: 't', calls: [{ ...call, tool }] }));
    expect(parseEngineMessage(approval('t'.repeat(64))).ok).toBe(true);
    expect(parseEngineMessage(approval('\u{1F600}'.repeat(64))).ok).toBe(true);
    expect(parseEngineMessage(approval('t'.repeat(65))).ok).toBe(false);
    expect(parseEngineMessage(frame(env('cards', { tab: 1, task: 't', cards: [{ ...card, tool: 't'.repeat(65) }] }))).ok).toBe(false);
  });

  it('limits a task_state reason and an error message to 2,000 characters', () => {
    const ts = (reason: string): string => frame(env('task_state', { tab: 1, task: 't', state: 'failed', reason }));
    expect(parseEngineMessage(ts('r'.repeat(2000))).ok).toBe(true);
    expect(parseEngineMessage(ts('\u{1F600}'.repeat(2000))).ok).toBe(true);
    expect(parseEngineMessage(ts('r'.repeat(2001))).ok).toBe(false);
    const er = (message: string): string => frame(env('error', { code: 'internal', message }));
    expect(parseEngineMessage(er('m'.repeat(2000))).ok).toBe(true);
    expect(parseEngineMessage(er('m'.repeat(2001))).ok).toBe(false);
  });

  it('takes an undo_report with more_failed, at most 100 listed steps, and never more_failed 0', () => {
    const failure = { step: 1, path: 'C:/x', reason: 'changed' };
    const ur = (extra: Record<string, unknown>): string => frame(env('undo_report', { re: 'x', task: 't', restored: 0, failed: [failure], ...extra }));
    const r = parseEngineMessage(ur({ more_failed: 148 }));
    expect(r.ok, r.ok ? '' : r.error).toBe(true);
    if (r.ok && r.value.type === 'undo_report') expect(r.value.more_failed).toBe(148);
    // What a command did stays: only a plain yes marks it.
    const kept = (v: unknown): unknown => {
      const k = parseEngineMessage(ur({ failed: [{ ...failure, kept: v }] }));
      return k.ok && k.value.type === 'undo_report' ? k.value.failed[0]?.kept : 'refused';
    };
    expect([kept(true), kept(false), kept('yes')]).toEqual([true, undefined, undefined]);
    expect(parseEngineMessage(ur({ more_failed: 0 })).ok).toBe(false);
    expect(parseEngineMessage(ur({ more_failed: -1 })).ok).toBe(false);
    expect(parseEngineMessage(ur({ failed: Array.from({ length: 100 }, () => failure) })).ok).toBe(true);
    expect(parseEngineMessage(ur({ failed: Array.from({ length: 101 }, () => failure) })).ok).toBe(false);
  });

  it('takes card paths: at most 8, each at most 512 characters, never empty', () => {
    const cards = (paths: unknown): string => frame(env('cards', { tab: 1, task: 't', cards: [{ ...card, paths }] }));
    const r = parseEngineMessage(cards(['C:\\Users\\me\\a.txt', 'C:/Users/me/b.txt']));
    expect(r.ok, r.ok ? '' : r.error).toBe(true);
    if (r.ok && r.value.type === 'cards') expect(r.value.cards[0]?.paths).toEqual(['C:\\Users\\me\\a.txt', 'C:/Users/me/b.txt']);
    expect(parseEngineMessage(cards([])).ok).toBe(true);
    expect(parseEngineMessage(cards(Array.from({ length: 8 }, (_, i) => `C:/p${i}`))).ok).toBe(true);
    expect(parseEngineMessage(cards(Array.from({ length: 9 }, (_, i) => `C:/p${i}`))).ok).toBe(false);
    expect(parseEngineMessage(cards(['p'.repeat(512)])).ok).toBe(true);
    expect(parseEngineMessage(cards(['\u{1F600}'.repeat(512)])).ok).toBe(true);
    expect(parseEngineMessage(cards(['p'.repeat(513)])).ok).toBe(false);
    expect(parseEngineMessage(cards([''])).ok).toBe(false);
    expect(parseEngineMessage(cards([7])).ok).toBe(false);
    expect(parseEngineMessage(cards('C:/a')).ok).toBe(false);
    // Absent is fine: a card before the node planned the call.
    const absent = parseEngineMessage(cards(undefined));
    expect(absent.ok && absent.value.type === 'cards' && absent.value.cards[0] && 'paths' in absent.value.cards[0]).toBe(false);
  });

  it('takes folder notes with the instructions only when they start with their own marker', () => {
    const block = { tab: 1, text: '[galamay instructions]\nx\n[/galamay instructions]' };
    const notes = '[galamay notes]\nUse tabs.\n[/galamay notes]';
    const ok = parseEngineMessage(frame(env('instructions', { ...block, notes })));
    expect(ok.ok && ok.value.type === 'instructions' ? ok.value.notes : null).toBe(notes);
    const none = parseEngineMessage(frame(env('instructions', block)));
    expect(none.ok && none.value.type === 'instructions' && 'notes' in none.value).toBe(false);
    for (const bad of ['Use tabs.', ' [galamay notes]\nx', '', 7, null]) {
      expect(parseEngineMessage(frame(env('instructions', { ...block, notes: bad }))).ok, `notes ${JSON.stringify(bad)}`).toBe(false);
    }
  });

  it('takes can_attach on a chat_ready as a boolean and nothing else', () => {
    const ready = { tab: 3, provider: 'mock', chat: 'c1', state: 'ready' };
    const r = parseExtensionMessage(frame(env('chat_ready', { ...ready, can_attach: false })));
    expect(r.ok && r.value.type === 'chat_ready' ? r.value.can_attach : null).toBe(false);
    expect(parseExtensionMessage(frame(env('chat_ready', ready))).ok).toBe(true);
    expect(parseExtensionMessage(frame(env('chat_ready', { ...ready, can_attach: 'no' }))).ok).toBe(false);
  });

  it('takes no_id on a chat_ready as a boolean and nothing else', () => {
    const ready = { tab: 3, provider: 'mock', chat: 'c1', state: 'ready' };
    for (const no_id of [true, false]) {
      const r = parseExtensionMessage(frame(env('chat_ready', { ...ready, no_id })));
      expect(r.ok && r.value.type === 'chat_ready' ? r.value.no_id : null).toBe(no_id);
    }
    expect(parseExtensionMessage(frame(env('chat_ready', { ...ready, no_id: 1 }))).ok).toBe(false);
  });

  it('limits a summary and a reason to 2,048 characters, counted as characters', () => {
    const cards = (summary: string): string => frame(env('cards', { tab: 1, task: 't', cards: [{ ...card, summary }] }));
    expect(parseEngineMessage(cards('s'.repeat(2048))).ok).toBe(true);
    expect(parseEngineMessage(cards('\u{1F600}'.repeat(2048))).ok).toBe(true);
    expect(parseEngineMessage(cards('s'.repeat(2049))).ok).toBe(false);
    const approval = (extra: Record<string, unknown>): string => frame(env('approval', { tab: 1, task: 't', calls: [{ ...call, ...extra }] }));
    expect(parseEngineMessage(approval({ summary: 's'.repeat(2048), reason: 'r'.repeat(2048) })).ok).toBe(true);
    expect(parseEngineMessage(approval({ summary: 's'.repeat(2049) })).ok).toBe(false);
    expect(parseEngineMessage(approval({ reason: 'r'.repeat(2049) })).ok).toBe(false);
  });

  /** Accepts at the bound (in plain and in 4-byte characters) and refuses one character over it. */
  function bound(name: string, make: (s: string) => unknown, max: number, min = 0): void {
    for (const ch of ['a', '\u{1F600}']) {
      const r = parseEngineMessage(frame(make(ch.repeat(max))));
      expect(r.ok, `${name} at ${max} ${ch.length > 1 ? 'astral ' : ''}characters: ${r.ok ? '' : r.error}`).toBe(true);
    }
    expect(parseEngineMessage(frame(make('a'.repeat(max + 1)))).ok, `${name} at ${max + 1}`).toBe(false);
    if (min > 0) expect(parseEngineMessage(frame(make(''))).ok, `${name} empty`).toBe(false);
  }

  it('holds every other text bound of the section, counted in characters', () => {
    const cards = (c: Record<string, unknown>): Record<string, unknown> => env('cards', { tab: 1, task: 't', cards: [{ ...card, ...c }] });
    const approval = (c: Record<string, unknown>): Record<string, unknown> => env('approval', { tab: 1, task: 't', calls: [{ ...call, ...c }] });
    bound('id', (s) => ({ ...env('pong', { re: 'x' }), id: s }), 64, 1);
    bound('re', (s) => env('pong', { re: s }), 64, 1);
    bound('card id', (s) => cards({ id: s }), 108, 1);
    bound('card call_id', (s) => cards({ call_id: s }), 32, 1);
    bound('preview call_id', (s) => approval({ call_id: s }), 32, 1);
    bound('detail.text', (s) => cards({ detail: { kind: 'text', text: s } }), 4000);
    bound('raw', (s) => cards({ raw: s }), 4000);
    bound('send_text text', (s) => env('send_text', { tab: 1, task: 't', seq: 1, text: s }), 24_000, 1);
    bound('instructions text', (s) => env('instructions', { tab: 1, text: s }), 100_000, 1);
    bound('instructions notes', (s) => env('instructions', { tab: 1, text: '[galamay instructions]\nx', notes: `[galamay notes]${s}` }), 7_985);
    const failure = (f: Record<string, unknown>): Record<string, unknown> =>
      env('undo_report', { re: 'x', task: 't', restored: 0, failed: [{ step: 1, path: 'C:/x', reason: 'r', ...f }] });
    bound('undo path', (s) => failure({ path: s }), 512);
    bound('undo reason', (s) => failure({ reason: s }), 500);
  });

  it('holds a preview to five effects, paths and sample entries of 512 characters, and takes the largest one', () => {
    const approval = (c: Record<string, unknown>): string => frame(env('approval', { tab: 1, task: 't', calls: [{ ...call, ...c }] }));
    const move = (n: number): Record<string, string> => ({ op: 'move', from: `C:/${'f'.repeat(n)}`, to: 'C:/t' });
    expect(parseEngineMessage(approval({ effects: [move(1)] })).ok).toBe(true);
    expect(parseEngineMessage(approval({ effects: [] })).ok).toBe(true);
    // One effect per call, or one overwrite per file of an fs.replace or a multi-file fs.edit, at most five.
    const over = (i: number): Record<string, string> => ({ op: 'overwrite', path: `C:/f${i}.txt` });
    expect(parseEngineMessage(approval({ effects: [0, 1, 2, 3, 4].map(over) })).ok).toBe(true);
    expect(parseEngineMessage(approval({ effects: [0, 1, 2, 3, 4, 5].map(over) })).ok).toBe(false);
    bound('effect path', (s) => env('approval', { tab: 1, task: 't', calls: [{ ...call, effects: [{ op: 'delete', path: s }] }] }), 512, 1);
    bound('effect from', (s) => env('approval', { tab: 1, task: 't', calls: [{ ...call, effects: [{ op: 'copy', from: s, to: 'C:/t' }] }] }), 512, 1);
    bound('effect to', (s) => env('approval', { tab: 1, task: 't', calls: [{ ...call, effects: [{ op: 'copy', from: 'C:/f', to: s }] }] }), 512, 1);
    bound('sample entry', (s) => env('approval', { tab: 1, task: 't', calls: [{ ...call, contents: { ...CONTENTS, sample: [s] } }] }), 512, 1);
    // The largest preview the node makes: summary and reason of 2,048, one move of two 512-character
    // paths and 20 sample entries of 512, in 4-byte characters too. It stays under 16,976 together.
    for (const ch of ['a', '\u{1F600}']) {
      const sample = Array.from({ length: 20 }, (_, i) => `${String(i).padStart(2, '0')}${ch.repeat(510)}`);
      const largest = {
        summary: ch.repeat(2048),
        reason: ch.repeat(2048),
        effects: [{ op: 'move', from: ch.repeat(512), to: ch.repeat(512) }],
        contents: { ...CONTENTS, sample },
      };
      const r = parseEngineMessage(approval(largest));
      expect(r.ok, r.ok ? '' : r.error).toBe(true);
    }
  });

  it('holds card detail items to 20 of 512 characters, and text and items to 4,000 together', () => {
    const cards = (d: Record<string, unknown>): string => frame(env('cards', { tab: 1, task: 't', cards: [{ ...card, detail: { kind: 'list', ...d } }] }));
    expect(parseEngineMessage(cards({ items: Array.from({ length: 20 }, (_, i) => `i${i}`) })).ok).toBe(true);
    expect(parseEngineMessage(cards({ items: Array.from({ length: 21 }, (_, i) => `i${i}`) })).ok).toBe(false);
    bound('detail item', (s) => env('cards', { tab: 1, task: 't', cards: [{ ...card, detail: { kind: 'list', items: [s] } }] }), 512);
    // 7 items of 512 (3,584) and a text of 416 fill 4,000 exactly; one character more is refused.
    const items = Array.from({ length: 7 }, () => 'i'.repeat(512));
    const full = parseEngineMessage(cards({ items, text: 't'.repeat(416) }));
    expect(full.ok, full.ok ? '' : full.error).toBe(true);
    expect(parseEngineMessage(cards({ items, text: 't'.repeat(417) })).ok).toBe(false);
    expect(parseEngineMessage(cards({ items: ['\u{1F600}'.repeat(512)], text: '\u{1F600}'.repeat(3488) })).ok).toBe(true);
  });

  it('takes synced with a count of tasks named, 0 included', () => {
    const synced = (extra: Record<string, unknown>): ReturnType<typeof parseEngineMessage> => parseEngineMessage(frame(env('synced', extra)));
    const r = synced({ tasks: 0 });
    expect(r.ok && r.value.type === 'synced' && r.value.tasks).toBe(0);
    expect(synced({ tasks: 100 }).ok).toBe(true);
    expect(synced({ tasks: -1 }).ok).toBe(false);
    expect(synced({ tasks: 1.5 }).ok).toBe(false);
    expect(synced({ tasks: '2' }).ok).toBe(false);
    expect(synced({}).ok).toBe(false);
  });

  it('refuses a message that breaks one bound as a whole, and cuts nothing', () => {
    // One card over its bound among good ones: the whole message is refused, not the one card.
    const r = parseEngineMessage(frame(env('cards', { tab: 1, task: 't', cards: [card, { ...card, id: 'c2', summary: 's'.repeat(2049) }, { ...card, id: 'c3' }] })));
    expect(r.ok).toBe(false);
    // At the bound, nothing is shortened.
    const long = 'x'.repeat(4000);
    const ok = parseEngineMessage(frame(env('cards', { tab: 1, task: 't', cards: [{ ...card, raw: long }] })));
    expect(ok.ok && ok.value.type === 'cards' && ok.value.cards[0]?.raw).toBe(long);
  });

  it('keeps the cause of pairing_closed, a cause it does not know included, and nothing else carries one', () => {
    const err = (extra: Record<string, unknown>): ReturnType<typeof parseEngineMessage> =>
      parseEngineMessage(frame(env('error', { re: 'x3', code: 'pairing_closed', message: 'closed', ...extra })));
    for (const cause of ['none_open', 'expired', 'replaced', 'cancelled', 'used', 'attempts', 'all_started', 'finishing', 'unfinished', 'locked', 'not_yet_invented']) {
      const r = err({ cause });
      expect(r.ok && r.value.type === 'error' && r.value.cause, cause).toBe(cause);
    }
    const none = err({});
    expect(none.ok && none.value.type === 'error' && 'cause' in none.value).toBe(false);
    expect(err({ cause: 7 }).ok).toBe(false);
    expect(err({ cause: '' }).ok).toBe(false);
    // At most 32 characters.
    expect(err({ cause: 'c'.repeat(32) }).ok).toBe(true);
    expect(err({ cause: 'c'.repeat(33) }).ok).toBe(false);
    // On any other code a cause is ignored, whatever it holds: the message is kept, without it.
    for (const cause of ['expired', 7, '', 'c'.repeat(5000), { x: 1 }]) {
      const other = parseEngineMessage(frame(env('error', { re: 'x', code: 'bad_code', message: 'm', cause })));
      expect(other.ok, JSON.stringify(cause).slice(0, 20)).toBe(true);
      expect(other.ok && other.value.type === 'error' && 'cause' in other.value).toBe(false);
    }
  });
});