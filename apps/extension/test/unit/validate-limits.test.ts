/**
 * The corners of the wire validator (protocol section 3): optional fields that
 * are there or not, texts counted in characters, and a whole message refused
 * for one thing in it that is wrong. validate.test.ts has the message types.
 */
import { describe, expect, it } from 'vitest';
import {
  isBadVersionAnswer,
  parseEngineMessage,
  parseExtensionMessage,
  utf8Length,
  validateEngineMessage,
  validateExtensionMessage,
  validateWireMessage,
} from '../../src/shared/validate.ts';
import { CALL_ID_CHARS, COMMAND_ARGS_CHARS, COMMAND_NAME_CHARS, PROGRESS_MESSAGE_CHARS, PROMPTS_CHARS, PROMPT_CHARS, PROMPT_NAME_CHARS } from '../../src/shared/protocol.ts';

const B64 = 'A'.repeat(43);
/** A character of two UTF-16 units. */
const WIDE = '\u{1D400}';
const env = (type: string, extra: Record<string, unknown> = {}): Record<string, unknown> => ({ v: 3, type, id: 'm1', ...extra });

const card = { id: 't1:c1', call_id: 'c1', tool: 'fs.move', summary: 'Move a file', status: 'running', reversible: false };
const cards = (over: Record<string, unknown>) => validateEngineMessage(env('cards', { tab: 1, task: 't1', cards: [{ ...card, ...over }] }));

const call = { call_id: 'c1', tool: 'fs.move', summary: 'Move report.pdf', risk: 'write', reversible: true, reason: 'Writes', effects: [], preview: B64 };
const approval = (over: Record<string, unknown>) => validateEngineMessage(env('approval', { tab: 1, task: 't1', calls: [{ ...call, ...over }] }));

const command = { program: 'git', args: ['status'], line: 'git status', background: false, wait_secs: 30, at_limit: 'stop' };
const run = (over: Record<string, unknown>) => approval({ risk: 'run', command: { ...command, ...over } });

const settings = (prompts: unknown) => validateEngineMessage(env('settings', { long_results_as_file: false, ai_attachments: true, prompts }));

/** Why the message was refused; empty when it was taken. */
const why = (r: { ok: boolean; error?: string }): string => (r.ok ? '' : (r.error ?? ''));

describe('a step card', () => {
  it('counts a text in characters, not in UTF-16 units', () => {
    expect(cards({ progress: { done: 1, message: WIDE.repeat(PROGRESS_MESSAGE_CHARS) } }).ok).toBe(true);
    expect(why(cards({ progress: { done: 1, message: WIDE.repeat(PROGRESS_MESSAGE_CHARS + 1) } }))).toContain('progress.message');
  });

  it('counts half of such a character as one', () => {
    const half = '\ud835';
    expect(cards({ skipped_after: `${half}a`.repeat(CALL_ID_CHARS / 2) }).ok).toBe(true);
    expect(cards({ skipped_after: `${half}a`.repeat(CALL_ID_CHARS / 2 + 1) }).ok).toBe(false);
  });

  it('keeps only what of its progress was said', () => {
    const r = cards({ progress: { done: 2 } });
    expect(r.ok && r.value).toMatchObject({ cards: [{ progress: { done: 2 } }] });
    expect(r.ok && Object.keys((r.value as { cards: Array<{ progress: object }> }).cards[0]?.progress ?? {})).toEqual(['done']);
  });
});

describe('the files a message names', () => {
  it('refuses a file asked for by an id that is not one', () => {
    const got = validateEngineMessage(env('attachment_part', { re: 'x', task: 't1', attachment: '../a', offset: 0, data: '', last: true }));
    expect(why(got)).toContain('attachment');
  });
});

describe('the saved prompts', () => {
  it('takes prompts with plain names', () => {
    const r = settings([{ name: 'review_2-b', text: 'Look again.' }]);
    expect(r.ok && r.value).toMatchObject({ prompts: [{ name: 'review_2-b', text: 'Look again.' }] });
  });

  it.each([
    ['a name with a space', [{ name: 'two words', text: 't' }]],
    ['a name in capitals', [{ name: 'Review', text: 't' }]],
    ['a name too long', [{ name: 'a'.repeat(PROMPT_NAME_CHARS + 1), text: 't' }]],
    ['two prompts of one name', [{ name: 'a', text: '1' }, { name: 'a', text: '2' }]],
    ['prompts too long together', Array.from({ length: Math.floor(PROMPTS_CHARS / PROMPT_CHARS) + 1 }, (_, i) => ({ name: `p${String(i)}`, text: 'x'.repeat(PROMPT_CHARS) }))],
    ['no prompt at all', []],
  ])('refuses %s', (_what, list) => {
    expect(settings(list).ok).toBe(false);
  });
});

describe('a command that waits for approval', () => {
  it('takes the input or the terminal it is typed into', () => {
    expect(run({ input: 'sh_1' }).ok).toBe(true);
    expect(run({ terminal: 'build-2' }).ok).toBe(true);
    expect(run({ limit_secs: 5 }).ok).toBe(true);
  });

  it.each([
    ['an argument that is not text', { args: ['status', 7] }, 'args[1]'],
    ['arguments too long together', { args: ['x'.repeat(COMMAND_ARGS_CHARS), 'y'] }, 'args'],
    ['an input name with other characters', { input: 'a b' }, 'input'],
    ['a terminal name with other characters', { terminal: 'a;rm' }, 'terminal'],
    ['a terminal name too long', { terminal: 'a'.repeat(COMMAND_NAME_CHARS + 1) }, 'terminal'],
    ['both an input and a terminal', { input: 'a', terminal: 'b' }, 'command'],
  ])('refuses %s', (_what, over, at) => {
    expect(why(run(over))).toContain(at);
  });
});

describe("a call of a server the user connected", () => {
  const external = { server: 'blender', tool: 'render', arguments: '{}', complete: true, read_only: false, destructive: false };

  it('is shown with its server and arguments', () => {
    expect(approval({ risk: 'external', external }).ok).toBe(true);
  });

  it.each([
    ['with the content of a file', { content: { kind: 'new', lines: [], added: 0, removed: 0, complete: true } }],
    ['with what a folder holds', { contents: { files: 1, folders: 0, bytes: 1, sample: [], more: 0, complete: true } }],
  ])('is refused when it comes %s: the user would see the wrong thing', (_what, over) => {
    expect(why(approval({ risk: 'external', external, ...over }))).toContain('external');
  });
});

describe('what the extension sends', () => {
  it('a delivery says why only when something went wrong', () => {
    const ok = validateExtensionMessage(env('delivery', { re: 'x', ok: true }));
    expect(ok.ok && 'error' in ok.value).toBe(false);
    const bad = validateExtensionMessage(env('delivery', { re: 'x', ok: false, error: 'composer_not_found' }));
    expect(bad.ok && bad.value).toMatchObject({ ok: false, error: 'composer_not_found' });
  });

  it('an undo of one step names it, an undo of the task does not', () => {
    const one = validateExtensionMessage(env('undo', { task: 't1', step: 0 }));
    expect(one.ok && one.value).toMatchObject({ task: 't1', step: 0 });
    const all = validateExtensionMessage(env('undo', { task: 't1' }));
    expect(all.ok && 'step' in all.value).toBe(false);
    expect(validateExtensionMessage(env('undo', { task: 't1', step: -1 })).ok).toBe(false);
  });

  it('is read from a frame and from a value alike, and refused alike', () => {
    expect(parseExtensionMessage(JSON.stringify(env('ping'))).ok).toBe(true);
    expect(parseExtensionMessage('not json').ok).toBe(false);
    expect(why(validateExtensionMessage([]))).toContain('$');
  });
});

describe('a message of either direction', () => {
  it('is told apart by its type', () => {
    const from = validateWireMessage(env('pong', { re: 'x' }));
    expect(from.ok && from.value.direction).toBe('engine');
    const to = validateWireMessage(env('ping'));
    expect(to.ok && to.value.direction).toBe('extension');
  });

  it.each([
    ['of the app with something wrong in it', env('pong'), '$.re'],
    ['of the extension with something wrong in it', env('stop'), 'task'],
    ['of a type that does not exist', env('launch'), '$'],
    ['without a type', { v: 3, id: 'm' }, 'type'],
    ['that is not an object', 'ping', '$'],
  ])('%s is refused, and says where', (_what, message, at) => {
    expect(why(validateWireMessage(message))).toContain(at);
  });

  it('a fault of the program is not taken for a bad message', () => {
    const faulty = {
      get v(): number {
        throw new Error('broken');
      },
    };
    expect(() => validateEngineMessage(faulty)).toThrow('broken');
  });
});

describe('the answer of an app of another version', () => {
  const answer = JSON.stringify({ v: 9, type: 'error', code: 'bad_version', message: 'm' });

  it('is known by its type and code alone', () => {
    expect(isBadVersionAnswer(answer)).toBe(true);
    // It never passes as a message of this version.
    expect(parseEngineMessage(answer).ok).toBe(false);
  });

  it.each([
    ['another error', JSON.stringify({ type: 'error', code: 'bad_message' })],
    ['another type', JSON.stringify({ type: 'welcome', code: 'bad_version' })],
    ['a list', JSON.stringify(['bad_version'])],
    ['not JSON', '{'],
    ['not text', { type: 'error', code: 'bad_version' }],
    ['far larger than such an answer is', JSON.stringify({ type: 'error', code: 'bad_version', pad: 'x'.repeat(70_000) })],
  ])('%s is not one', (_what, raw) => {
    expect(isBadVersionAnswer(raw)).toBe(false);
  });
});

describe('the size of a frame', () => {
  it.each([
    ['ASCII', 'abc'],
    ['two bytes a character', 'äö'],
    ['three bytes a character', '€€'],
    ['a character of two units', `a${WIDE}b`],
    ['half of one at the end', 'a\ud835'],
    ['half of one before another character', '\ud835a'],
    ['the second half alone', '\udc00'],
  ])('is counted in bytes: %s', (_what, s) => {
    expect(utf8Length(s)).toBe(new TextEncoder().encode(s).length);
  });
});
