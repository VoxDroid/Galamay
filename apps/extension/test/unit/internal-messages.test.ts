/**
 * The messages between the extension's own parts. A content script runs next
 * to a hostile page, so what is not exactly a message must be refused, and
 * what is taken on carries only the fields of its kind.
 */
import { describe, expect, it } from 'vitest';
import {
  MAX_CHOSEN,
  chatKey,
  newSession,
  newerFirst,
  parseBgToContent,
  parseContentMessage,
  parsePanelMessage,
  SESSION_PATTERN,
  type TaskView,
} from '../../src/shared/internal.ts';
import {
  ATTACHMENTS_MAX,
  ATTACHMENT_BYTES_MAX,
  ATTACHMENT_MIME_CHARS,
  ATTACHMENT_NAME_CHARS,
  CHAT_MODEL_CHARS,
  PROBE_CHECK_NAMES,
  PROBE_COMPOSER_CHARS_MAX,
  PROBE_FOUND_MAX,
  PROMPT_CHARS,
  PROMPT_NAME_CHARS,
  PROMPTS_MAX,
  REPLY_MAX_CHARS,
} from '../../src/shared/protocol.ts';
import { PAGES_FILE_CHARS_MAX } from '../../src/shared/attach-page.ts';

const SESSION = 'A'.repeat(22);
const conv = { chatId: null, session: SESSION };
/** 32 bytes in the wire form, as a call preview is. */
const PREVIEW = 'A'.repeat(43);
const long = (n: number): string => 'x'.repeat(n);

type Msg = Record<string, unknown>;

/** `[what, the message]`: each is taken as it is, and an extra field is left behind. */
function takes(parse: (x: unknown) => unknown, rows: Array<[string, Msg, unknown?]>): void {
  it.each(rows.map(([what, message, expected]) => [what, message, expected] as const))('takes %s, without fields that are not its own', (_what, message, expected) => {
    expect(parse({ ...message, extra: '<script>' })).toEqual(expected ?? message);
  });
}

function refuses(parse: (x: unknown) => unknown, rows: Array<[string, unknown]>): void {
  it.each(rows)('refuses %s', (_what, message) => {
    expect(parse(message)).toBeNull();
  });
}

const NOT_MESSAGES: Array<[string, unknown]> = [
  ['nothing', undefined],
  ['null', null],
  ['a string', 'subscribe'],
  ['a number', 7],
  ['a list', [{ k: 'subscribe' }]],
  ['an object without a kind', {}],
  ['a kind that does not exist', { k: 'shell' }],
  ['a kind that is not text', { k: 1 }],
];

describe('a message from a content script', () => {
  const state = { ...conv, state: 'ready' };
  const hello = { k: 'hello', ...state, inflight: ['t1/1'] };
  const done = { k: 'assistant_done', ...conv, turn: 1, text: 'hi', chars: 2, complete: true };
  const probe = { k: 'probe_result', rid: 'r1', ok: true, checks: [{ name: PROBE_CHECK_NAMES[0], found: 1 }], busy: false, composerChars: 0 };

  takes(parseContentMessage, [
    ['a hello, with nothing lost and nothing wrong when it says neither', hello, { ...hello, lost: 0, problems: [], notes: [] }],
    ['a hello that lost messages', { ...hello, lost: 3, problems: ['design'], notes: ['web_search'] }],
    ['a state', { k: 'state', ...state }, { k: 'state', ...state, problems: [], notes: [] }],
    ['a user message', { k: 'user_message', ...conv, text: 'go', turn: 1 }],
    ['a message of Galamay typed for the app', { k: 'user_message', ...conv, text: 'go', turn: 2, own: true }],
    ['what turn is waited for', { k: 'expect', ...conv, turn: 4 }],
    ['a finished reply', done],
    ['a reply that replaces one', { ...done, again: true }],
    ['a reply too large to carry: its length alone', { ...done, text: null, chars: REPLY_MAX_CHARS + 1 }],
    ['a regenerated reply too large to carry', { ...done, text: null, chars: REPLY_MAX_CHARS + 1, again: true }],
    ['a reply that could not be read', { k: 'reply_unread', ...conv, turn: 1 }],
    ['a delivery', { k: 'delivery', rid: 'r', key: 't/1', ok: true }],
    ['a delivery that failed', { k: 'delivery', rid: 'r', key: 't/1', ok: false, error: 'composer_not_found' }],
    ['instructions delivered', { k: 'instructions_delivered', chatId: 'c1', hash: 'h' }],
    ['instructions to give again', { k: 'instructions_again', chatId: 'c1' }],
    ['a prompt that did not fit', { k: 'insert_failed' }],
    ['a message held back', { k: 'send_blocked', reason: 'not_inserted' }],
    ['a message made an attachment by the site', { k: 'send_blocked', reason: 'pasted_as_attachment' }],
    ['whether the chat is used', { k: 'in_use', on: true, chatId: null, remember: false }],
    ['a probe it was asked for', probe],
    ['a probe it ran by itself', { ...probe, rid: null }],
    ['a waiting page file', { k: 'page_file', waiting: true }],
    ['an attached page', { k: 'attach_result', rid: 'r', error: null }],
    ['a page that could not be attached', { k: 'attach_result', rid: 'r', error: 'no room' }],
    ['a say that went out', { k: 'say_result', rid: 'r', ok: true }],
    ['a say that did not', { k: 'say_result', rid: 'r', ok: false, error: 'chat_busy' }],
    ['a title', { k: 'title', title: 'Plan the trip' }],
    ['no title', { k: 'title', title: '' }],
    ['how the page is shown', { k: 'page', hidden: true, mode: 'task', model: 'A model' }],
    ['a page without mode or model', { k: 'page', hidden: false, mode: null, model: null }],
    ['a mode switched', { k: 'mode_result', rid: 'r', result: 'ok', mode: 'task' }],
    ['a mode not switched', { k: 'mode_result', rid: 'r', result: 'not_available', mode: null }],
    ['a send held', { k: 'held', key: 't/1', on: true }],
    ['a send parked', { k: 'parked', key: 't/1', on: false }],
    ['a wait before sending again', { k: 'resend', at: 5000, attempt: 1, of: 3 }],
  ]);

  refuses(parseContentMessage, [
    ...NOT_MESSAGES,
    ['a hello with no session', { k: 'hello', chatId: null, state: 'ready', inflight: [] }],
    ['a hello with a short session', { ...hello, session: 'short' }],
    ['a hello with a session that is not plain characters', { ...hello, session: `${long(20)}<>` }],
    ['a hello with an empty chat id', { ...hello, chatId: '' }],
    ['a hello with a chat id too long', { ...hello, chatId: long(257) }],
    ['a hello with a chat id that is a number', { ...hello, chatId: 5 }],
    ['a hello in an unknown state', { ...hello, state: 'bored' }],
    ['a hello with no list of sends', { ...hello, inflight: 't1/1' }],
    ['a hello with too many sends', { ...hello, inflight: Array.from({ length: 1001 }, () => 'k') }],
    ['a hello with a send key that is not text', { ...hello, inflight: [1] }],
    ['a hello with a send key too long', { ...hello, inflight: [long(601)] }],
    ['a hello that lost less than none', { ...hello, lost: -1 }],
    ['a hello that lost part of one', { ...hello, lost: 1.5 }],
    ['a hello with an unknown problem', { ...hello, problems: ['fire'] }],
    ['a hello with a problem that is not text', { ...hello, problems: [1] }],
    ['a hello with problems that are not a list', { ...hello, problems: 'design' }],
    ['a hello with a list of problems too long', { ...hello, problems: ['design', 'design', 'design', 'design', 'design'] }],
    ['a hello with an unknown note', { ...hello, notes: ['x'] }],
    ['a state of no conversation', { k: 'state', state: 'ready' }],
    ['a state that is unknown', { k: 'state', ...conv, state: 'bored' }],
    ['a state with a bad problem list', { k: 'state', ...state, problems: ['fire'] }],
    ['a state with too many notes', { k: 'state', ...state, notes: ['background', 'background', 'background', 'background'] }],
    ['a user message without conversation', { k: 'user_message', text: 'go', turn: 1 }],
    ['a user message marked own as text', { k: 'user_message', ...conv, text: 'go', turn: 1, own: 'yes' }],
    ['a user message marked not own', { k: 'user_message', ...conv, text: 'go', turn: 1, own: false }],
    ['a user message with no text', { k: 'user_message', ...conv, turn: 1 }],
    ['a user message over the size limit', { k: 'user_message', ...conv, text: long(1024 * 1024 + 1), turn: 1 }],
    ['a user message of turn 0', { k: 'user_message', ...conv, text: 'go', turn: 0 }],
    ['an expect without a turn', { k: 'expect', ...conv }],
    ['an expect of no conversation', { k: 'expect', turn: 1 }],
    ['a reply of no conversation', { ...done, session: undefined }],
    ['a reply without a turn', { ...done, turn: '1' }],
    ['a reply that does not say whether it is complete', { ...done, complete: undefined }],
    ['a reply with no length', { ...done, chars: undefined }],
    ['a reply marked again with something else', { ...done, again: false }],
    ['a reply left out although it was small enough', { ...done, text: null, chars: REPLY_MAX_CHARS }],
    ['a reply whose text is not text', { ...done, text: 5 }],
    ['an unread reply of no conversation', { k: 'reply_unread', turn: 1 }],
    ['an unread reply without a turn', { k: 'reply_unread', ...conv }],
    ['a delivery without a request id', { k: 'delivery', key: 't/1', ok: true }],
    ['a delivery without a key', { k: 'delivery', rid: 'r', ok: true }],
    ['a delivery without an outcome', { k: 'delivery', rid: 'r', key: 't/1', ok: 'yes' }],
    ['a delivery with an error that is not text', { k: 'delivery', rid: 'r', key: 't/1', ok: false, error: 3 }],
    ['a delivery with an error too long', { k: 'delivery', rid: 'r', key: 't/1', ok: false, error: long(513) }],
    ['instructions delivered to no chat', { k: 'instructions_delivered', chatId: null, hash: 'h' }],
    ['instructions delivered to a bad chat', { k: 'instructions_delivered', chatId: 1, hash: 'h' }],
    ['instructions delivered without a hash', { k: 'instructions_delivered', chatId: 'c' }],
    ['instructions again in no chat', { k: 'instructions_again', chatId: null }],
    ['instructions again in a bad chat', { k: 'instructions_again', chatId: '' }],
    ['a block with no reason', { k: 'send_blocked' }],
    ['a block with an unknown reason', { k: 'send_blocked', reason: 'because' }],
    ['in use without saying which way', { k: 'in_use', chatId: null, remember: false }],
    ['in use of a bad chat', { k: 'in_use', on: true, chatId: 4, remember: false }],
    ['in use without saying whether to remember', { k: 'in_use', on: true, chatId: null }],
    ['a probe with a request id too long', { ...probe, rid: long(129) }],
    ['a probe without checks', { ...probe, checks: undefined }],
    ['a probe with more checks than there are parts', { ...probe, checks: Array.from({ length: PROBE_CHECK_NAMES.length + 1 }, () => ({ name: 'composer', found: 0 })) }],
    ['a probe with a check that is not one', { ...probe, checks: [null] }],
    ['a probe of an unknown part', { ...probe, checks: [{ name: 'password', found: 1 }] }],
    ['a probe of a part that is not text', { ...probe, checks: [{ name: 2, found: 1 }] }],
    ['a probe naming a part twice', { ...probe, checks: [probe.checks[0], probe.checks[0]] }],
    ['a probe counting in words', { ...probe, checks: [{ name: 'composer', found: 'two' }] }],
    ['a probe counting halves', { ...probe, checks: [{ name: 'composer', found: 0.5 }] }],
    ['a probe counting less than none', { ...probe, checks: [{ name: 'composer', found: -1 }] }],
    ['a probe counting over the limit', { ...probe, checks: [{ name: 'composer', found: PROBE_FOUND_MAX + 1 }] }],
    ['a probe with no verdict', { ...probe, ok: 1 }],
    ['a probe that does not say whether the chat is busy', { ...probe, busy: undefined }],
    ['a probe with no count of typed characters', { ...probe, composerChars: '0' }],
    ['a probe with half a typed character', { ...probe, composerChars: 0.5 }],
    ['a probe with a negative count of typed characters', { ...probe, composerChars: -1 }],
    ['a probe with too many typed characters', { ...probe, composerChars: PROBE_COMPOSER_CHARS_MAX + 1 }],
    ['a page file answer that is not yes or no', { k: 'page_file', waiting: 1 }],
    ['an attach answer for no request', { k: 'attach_result', rid: '', error: null }],
    ['an attach answer with a request id that is not text', { k: 'attach_result', rid: 1, error: null }],
    ['an attach answer that does not say the outcome', { k: 'attach_result', rid: 'r' }],
    ['a say answer without a request id', { k: 'say_result', ok: true }],
    ['a say answer for no request', { k: 'say_result', rid: '', ok: true }],
    ['a say answer without an outcome', { k: 'say_result', rid: 'r' }],
    ['a say answer with an error too long', { k: 'say_result', rid: 'r', ok: false, error: long(513) }],
    ['a title too long', { k: 'title', title: long(121) }],
    ['a page that does not say whether it is hidden', { k: 'page', mode: null, model: null }],
    ['a page in an unknown mode', { k: 'page', hidden: false, mode: 'turbo', model: null }],
    ['a page with a mode that is not text', { k: 'page', hidden: false, mode: 1, model: null }],
    ['a page with a model name far too long', { k: 'page', hidden: false, mode: null, model: long(4 * CHAT_MODEL_CHARS + 1) }],
    ['a mode answer for no request', { k: 'mode_result', rid: '', result: 'ok', mode: null }],
    ['a mode answer without a request id', { k: 'mode_result', result: 'ok', mode: null }],
    ['a mode answer with an unknown result', { k: 'mode_result', rid: 'r', result: 'maybe', mode: null }],
    ['a mode answer with a result that is not text', { k: 'mode_result', rid: 'r', result: 1, mode: null }],
    ['a mode answer in an unknown mode', { k: 'mode_result', rid: 'r', result: 'ok', mode: 'turbo' }],
    ['a mode answer that says no mode at all', { k: 'mode_result', rid: 'r', result: 'ok' }],
    ['a held send without a key', { k: 'held', on: true }],
    ['a parked send that does not say which way', { k: 'parked', key: 't/1' }],
    ['a wait until no time', { k: 'resend', at: 'soon', attempt: 1, of: 3 }],
    ['a wait until a time that never comes', { k: 'resend', at: Number.POSITIVE_INFINITY, attempt: 1, of: 3 }],
    ['a wait until before time began', { k: 'resend', at: -1, attempt: 1, of: 3 }],
    ['a wait with no try number', { k: 'resend', at: 1, of: 3 }],
    ['a wait with no number of tries', { k: 'resend', at: 1, attempt: 1 }],
    ['a wait past its last try', { k: 'resend', at: 1, attempt: 4, of: 3 }],
    ['a wait of endless tries', { k: 'resend', at: 1, attempt: 1, of: 11 }],
  ]);

  it('a probe trace is checked again: only fixed words and numbers are passed on', () => {
    const good = { at: 12, text: 'composer:found(1)' };
    const out = parseContentMessage({ ...probe, trace: [good, { at: 13, text: 'The user wrote: My Secret' }, 'x'] });
    expect(out).toMatchObject({ trace: [good] });
    expect(JSON.stringify(out)).not.toContain('Secret');
  });

  it('keeps its own copy of the list of sends', () => {
    const inflight = ['t1/1'];
    const out = parseContentMessage({ ...hello, inflight });
    inflight.push('later');
    expect(out).toMatchObject({ inflight: ['t1/1'] });
  });
});

describe('a message from the side panel or the pairing page', () => {
  const call = { call_id: 'c1', preview: PREVIEW };
  const decision = { k: 'decision', task: 't1', calls: [call], allow: true, remember: 'once' };
  const attach = { k: 'attach_page', req: 1, tab: 0, name: 'page-example.org.txt', text: 'the page' };

  takes(parsePanelMessage, [
    ['subscribe', { k: 'subscribe' }],
    ['unpair', { k: 'unpair' }],
    ['reconnect', { k: 'reconnect' }],
    ['a decision', decision],
    ['a refusal for the whole task', { ...decision, allow: false, remember: 'task' }],
    ['dismiss', { k: 'dismiss', id: 0 }],
    ['a mode', { k: 'mode', mode: 'off' }],
    ['a site switched off', { k: 'switch', on: false, provider: 'mock' }],
    ['a chat to use', { k: 'use', tab: 0, on: true }],
    ['collapsing', { k: 'collapse', on: false }],
    ['skipping a card', { k: 'skip_card', on: true }],
    ['no gap between messages', { k: 'pacing', provider: 'mock', ms: 0 }],
    ['the longest gap between messages', { k: 'pacing', provider: 'mock', ms: 60_000 }],
    ['instructions again', { k: 'again', tab: 3 }],
    ['a saved prompt to insert', { k: 'insert', tab: 3, name: 'review' }],
    ['a probe', { k: 'probe', tab: 3 }],
    ['a claim on a permission question', { k: 'page_access', id: 'ab-12', open: true }],
    ['a file said gone', { k: 'file_gone', tab: 3 }],
    ['a page to attach', attach],
    ['send now', { k: 'send_now', tab: 3 }],
    ['continue', { k: 'continue', task: 't1' }],
    ['stopping one call', { k: 'stop_call', task: 't1', callId: 'c1' }],
    ['lowering the mode', { k: 'set_mode', mode: 'manual' }],
    ['stop', { k: 'stop', task: 't1' }],
    ['undo', { k: 'undo', task: 't1' }],
    ['a pairing code with a leading zero', { k: 'pair', code: '012345', req: 1 }],
  ]);

  refuses(parsePanelMessage, [
    ...NOT_MESSAGES,
    ['a decision for no task', { ...decision, task: '' }],
    ['a decision for a task id too long', { ...decision, task: long(257) }],
    ['a decision for a task id that is not text', { ...decision, task: 1 }],
    ['a decision with no list of calls', { ...decision, calls: call }],
    ['a decision about nothing', { ...decision, calls: [] }],
    ['a decision about more calls than one request holds', { ...decision, calls: Array.from({ length: 51 }, (_, i) => ({ ...call, call_id: `c${i}` })) }],
    ['a decision with a call that is not one', { ...decision, calls: ['c1'] }],
    ['a decision with a call without an id', { ...decision, calls: [{ preview: PREVIEW }] }],
    ['a decision with an empty call id', { ...decision, calls: [{ ...call, call_id: '' }] }],
    ['a decision with a call id far too long', { ...decision, calls: [{ ...call, call_id: long(4097) }] }],
    // Without the preview the app could run something other than what was shown.
    ['a decision without what was shown', { ...decision, calls: [{ call_id: 'c1' }] }],
    ['a decision with a preview that is not one', { ...decision, calls: [{ call_id: 'c1', preview: 'abc' }] }],
    ['a decision naming a call twice', { ...decision, calls: [call, call] }],
    ['a decision that is neither yes nor no', { ...decision, allow: 'true' }],
    ['a decision that does not say how long', { ...decision, remember: undefined }],
    ['a decision to be remembered for ever', { ...decision, remember: 'always' }],
    ['dismissing no notice', { k: 'dismiss', id: -1 }],
    ['an unknown mode', { k: 'mode', mode: 'sometimes' }],
    ['a mode that is not text', { k: 'mode', mode: true }],
    ['a switch that does not say which way', { k: 'switch', provider: 'mock' }],
    ['a switch of no site', { k: 'switch', on: true, provider: '' }],
    ['a switch of a site id too long', { k: 'switch', on: true, provider: long(65) }],
    ['use in no tab', { k: 'use', on: true }],
    ['use in half a tab', { k: 'use', tab: 1.5, on: true }],
    ['use in a negative tab', { k: 'use', tab: -1, on: true }],
    ['use that does not say which way', { k: 'use', tab: 1 }],
    ['collapsing without saying which way', { k: 'collapse' }],
    ['skipping without saying which way', { k: 'skip_card', on: 0 }],
    ['a gap that is not a number', { k: 'pacing', provider: 'mock', ms: '5' }],
    ['a gap that never ends', { k: 'pacing', provider: 'mock', ms: Number.POSITIVE_INFINITY }],
    ['a negative gap', { k: 'pacing', provider: 'mock', ms: -1 }],
    ['a gap over a minute', { k: 'pacing', provider: 'mock', ms: 60_001 }],
    ['a gap for no site', { k: 'pacing', provider: '', ms: 1 }],
    ['a gap for a site that is not text', { k: 'pacing', provider: 3, ms: 1 }],
    ['instructions again in no tab', { k: 'again' }],
    ['instructions again in half a tab', { k: 'again', tab: 0.5 }],
    ['instructions again in a negative tab', { k: 'again', tab: -2 }],
    ['inserting into no tab', { k: 'insert', name: 'a' }],
    ['inserting into half a tab', { k: 'insert', tab: 0.5, name: 'a' }],
    ['inserting into a negative tab', { k: 'insert', tab: -1, name: 'a' }],
    ['inserting a name too long', { k: 'insert', tab: 1, name: long(PROMPT_NAME_CHARS + 1) }],
    ['a probe of no tab', { k: 'probe', tab: '1' }],
    ['a probe of half a tab', { k: 'probe', tab: 1.1 }],
    ['a probe of a negative tab', { k: 'probe', tab: -1 }],
    ['a claim without an id', { k: 'page_access', open: true }],
    ['a claim with an id that is not plain', { k: 'page_access', id: 'a b', open: true }],
    ['a claim that does not say which way', { k: 'page_access', id: 'a' }],
    ['a file gone from no tab', { k: 'file_gone' }],
    ['a file gone from half a tab', { k: 'file_gone', tab: 2.5 }],
    ['a file gone from a negative tab', { k: 'file_gone', tab: -1 }],
    ['a page for no request', { ...attach, req: 1.5 }],
    ['a page for no tab', { ...attach, tab: null }],
    ['a page for half a tab', { ...attach, tab: 0.5 }],
    ['a page for a negative tab', { ...attach, tab: -1 }],
    ['a page file that is not a text file', { ...attach, name: 'run.exe' }],
    ['a page file name with a folder', { ...attach, name: '../page.txt' }],
    ['a page file name with a Windows folder', { ...attach, name: 'a\\page.txt' }],
    ['a page file name too long', { ...attach, name: `${long(77)}.txt` }],
    ['a page file name that is not text', { ...attach, name: 1 }],
    ['a page file too large', { ...attach, text: long(PAGES_FILE_CHARS_MAX + 1) }],
    ['send now in no tab', { k: 'send_now' }],
    ['send now in half a tab', { k: 'send_now', tab: 0.5 }],
    ['send now in a negative tab', { k: 'send_now', tab: -1 }],
    ['continue with no task', { k: 'continue' }],
    ['stopping a call of no task', { k: 'stop_call', callId: 'c' }],
    ['stopping no call', { k: 'stop_call', task: 't' }],
    ['stopping an empty call', { k: 'stop_call', task: 't', callId: '' }],
    ['a mode of the app that does not exist', { k: 'set_mode', mode: 'root' }],
    ['a mode of the app that is not text', { k: 'set_mode', mode: 2 }],
    ['stop of no task', { k: 'stop' }],
    ['undo of an empty task id', { k: 'undo', task: '' }],
    ['a code of five digits', { k: 'pair', code: '12345', req: 1 }],
    ['a code of seven digits', { k: 'pair', code: '1234567', req: 1 }],
    ['a code with a letter', { k: 'pair', code: '12345a', req: 1 }],
    ['a code as a number', { k: 'pair', code: 123456, req: 1 }],
    ['a code without a request number', { k: 'pair', code: '123456' }],
  ]);
});

describe('a message from the background worker to a page', () => {
  const init = { k: 'init', instructions: null, delivered: {}, reported: {} };
  const defaults = { k: 'init', instructions: null, delivered: {}, expect: null, reported: {}, turns: {}, mode: 'ask', chosen: [], collapse: true, skipCard: true };

  takes(parseBgToContent, [
    // What is not said does nothing until the user chooses a chat.
    ['a start that says only the necessary', init, defaults],
    [
      'a full start',
      { k: 'init', instructions: 'i', delivered: { c: 'h' }, expect: { key: 'c', turn: 2 }, reported: { c: 1 }, turns: { c: 2 }, mode: 'every', chosen: ['c'], collapse: false, skipCard: false },
    ],
    ['the turns used', { k: 'turns', turns: { c: 1 } }],
    ['the instructions', { k: 'instructions', text: 'i' }],
    ['a text to send', { k: 'send_text', rid: 'r', key: 't/1', text: 'x' }],
    ['a text to send with files for a task', { k: 'send_text', rid: 'r', key: 't/1', text: 'x', task: 't', files: ATTACHMENTS_MAX }],
    ['a file', { k: 'file', key: 't/1', index: 0, name: 'a.png', mime: 'image/png', b64: 'AAAA' }],
    ['that the file is gone', { k: 'file_gone' }],
    ['a page to attach', { k: 'attach', rid: 'r', name: 'page-a.org.txt', text: 't' }],
    ['stop', { k: 'stop_reply' }],
    ['a chip word', { k: 'chip', word: 'needs approval' }],
    ['a mode', { k: 'mode', mode: 'off' }],
    ['use', { k: 'use', on: true }],
    ['the chosen chats', { k: 'chosen', ids: ['a'] }],
    ['collapsing', { k: 'collapse', on: false }],
    ['skipping a card', { k: 'skip_card', on: false }],
    ['the instructions once more', { k: 'again' }],
    ['a language', { k: 'language', code: 'de', texts: { Stop: 'Halt', files: ['Datei', 'Dateien'] } }],
    ['a language with a region', { k: 'language', code: 'pt-BR', texts: {} }],
    ['the saved prompts', { k: 'prompts', list: [{ name: 'a', text: 'do' }] }],
    ['a prompt to insert', { k: 'insert', prompt: { name: 'a', text: 'do' } }],
    ['that nothing is going on', { k: 'activity', a: null }],
    ['what is going on', { k: 'activity', a: { kind: 'ai' } }],
    ['send what is typed', { k: 'send_typed' }],
    ['a probe', { k: 'probe', rid: 'r' }],
    ['a probe with its trace', { k: 'probe', rid: 'r', trace: true }],
    ['a say', { k: 'say', rid: 'r', text: 'hello' }],
    ['a say to be typed at once', { k: 'say', rid: 'r', text: 'hello', now: true }],
    ['a say for one conversation', { k: 'say', rid: 'r', text: 'hello', conv }],
    ['a say for one conversation at once', { k: 'say', rid: 'r', text: 'hello', conv, now: true }],
    ['a switch of the site mode', { k: 'set_mode', rid: 'r', mode: 'task', anyChat: false }],
  ]);

  refuses(parseBgToContent, [
    ...NOT_MESSAGES,
    ['a start without the instructions field', { k: 'init', delivered: {}, reported: {} }],
    ['a start with instructions that are not text', { ...init, instructions: 1 }],
    ['a start without what was delivered', { ...init, delivered: null }],
    ['a start without what was reported', { ...init, reported: [] }],
    ['instructions that are not text', { k: 'instructions', text: 1 }],
    ['a send without a request id', { k: 'send_text', key: 'k', text: 't' }],
    ['a send without a key', { k: 'send_text', rid: 'r', text: 't' }],
    ['a send without text', { k: 'send_text', rid: 'r', key: 'k' }],
    ['a send for a task id too long', { k: 'send_text', rid: 'r', key: 'k', text: 't', task: long(65) }],
    ['a send with no file at all announced', { k: 'send_text', rid: 'r', key: 'k', text: 't', files: 0 }],
    ['a send with half a file', { k: 'send_text', rid: 'r', key: 'k', text: 't', files: 1.5 }],
    ['a send with a file count that is not a number', { k: 'send_text', rid: 'r', key: 'k', text: 't', files: '1' }],
    ['a send with more files than allowed', { k: 'send_text', rid: 'r', key: 'k', text: 't', files: ATTACHMENTS_MAX + 1 }],
    ['a switch of the site mode for no request', { k: 'set_mode', rid: '', mode: 'task', anyChat: true }],
    ['a switch of the site mode without a request id', { k: 'set_mode', mode: 'task', anyChat: true }],
    ['a switch that does not say for which chats', { k: 'set_mode', rid: 'r', mode: 'task' }],
    ['a switch to an unknown site mode', { k: 'set_mode', rid: 'r', mode: 'turbo', anyChat: true }],
    ['a switch to a site mode that is not text', { k: 'set_mode', rid: 'r', mode: null, anyChat: true }],
    ['an unknown chip word', { k: 'chip', word: 'hacked' }],
    ['a chip word that is not text', { k: 'chip', word: 1 }],
    ['an unknown mode', { k: 'mode', mode: 'x' }],
    ['use that does not say which way', { k: 'use' }],
    ['chosen chats that are not a list', { k: 'chosen', ids: 'a' }],
    ['collapsing without saying which way', { k: 'collapse', on: 'no' }],
    ['skipping without saying which way', { k: 'skip_card' }],
    ['a language without a code', { k: 'language', texts: {} }],
    ['a language code that is a path', { k: 'language', code: '../de', texts: {} }],
    ['a language without texts', { k: 'language', code: 'de' }],
    ['a language with no texts at all', { k: 'language', code: 'de', texts: null }],
    ['a language with texts as a list', { k: 'language', code: 'de', texts: ['a'] }],
    ['a language with a text that is a number', { k: 'language', code: 'de', texts: { a: 1 } }],
    ['a language with a list that holds a number', { k: 'language', code: 'de', texts: { a: ['b', 1] } }],
    ['prompts that are not a list', { k: 'prompts', list: {} }],
    ['more prompts than can be saved', { k: 'prompts', list: Array.from({ length: PROMPTS_MAX + 1 }, () => ({ name: 'a', text: 'b' })) }],
    ['prompts of which one is bad', { k: 'prompts', list: [{ name: 'a', text: 'b' }, { name: 'c' }] }],
    ['a prompt that is not one', { k: 'insert', prompt: 'a' }],
    ['a prompt with a name too long', { k: 'insert', prompt: { name: long(PROMPT_NAME_CHARS + 1), text: 't' } }],
    ['a prompt with a text too long', { k: 'insert', prompt: { name: 'a', text: long(2 * PROMPT_CHARS + 1) } }],
    ['an activity of no known kind', { k: 'activity', a: { kind: 'dancing' } }],
    ['an activity left out', { k: 'activity' }],
    ['a probe without a request id', { k: 'probe' }],
    ['a probe for no request', { k: 'probe', rid: '' }],
    ['a say without a request id', { k: 'say', text: 't' }],
    ['a say for no request', { k: 'say', rid: '', text: 't' }],
    ['a say without text', { k: 'say', rid: 'r' }],
    ['a say of nothing', { k: 'say', rid: 'r', text: '' }],
    ['a say longer than the app may send', { k: 'say', rid: 'r', text: long(16_001) }],
    ['a say with now as text', { k: 'say', rid: 'r', text: 't', now: 'yes' }],
    ['a say with now switched off', { k: 'say', rid: 'r', text: 't', now: false }],
    // A conversation that cannot be checked must not become "any conversation".
    ['a say for a conversation that is not one', { k: 'say', rid: 'r', text: 't', conv: 'c1' }],
    ['a say for a conversation without a session', { k: 'say', rid: 'r', text: 't', conv: { chatId: 'c1' } }],
    ['a say for no conversation at all', { k: 'say', rid: 'r', text: 't', conv: null }],
    ['a file without a key', { k: 'file', index: 0, name: 'a', mime: 'b', b64: '' }],
    ['a file without a place', { k: 'file', key: 'k', name: 'a', mime: 'b', b64: '' }],
    ['a file at half a place', { k: 'file', key: 'k', index: 0.5, name: 'a', mime: 'b', b64: '' }],
    ['a file before the first place', { k: 'file', key: 'k', index: -1, name: 'a', mime: 'b', b64: '' }],
    ['a file after the last place', { k: 'file', key: 'k', index: ATTACHMENTS_MAX, name: 'a', mime: 'b', b64: '' }],
    ['a file without a name', { k: 'file', key: 'k', index: 0, mime: 'b', b64: '' }],
    ['a file with a name too long', { k: 'file', key: 'k', index: 0, name: long(ATTACHMENT_NAME_CHARS + 1), mime: 'b', b64: '' }],
    ['a file with a type too long', { k: 'file', key: 'k', index: 0, name: 'a', mime: long(ATTACHMENT_MIME_CHARS + 1), b64: '' }],
    ['a file without its bytes', { k: 'file', key: 'k', index: 0, name: 'a', mime: 'b' }],
    ['a file too large', { k: 'file', key: 'k', index: 0, name: 'a', mime: 'b', b64: long(Math.ceil(ATTACHMENT_BYTES_MAX / 3) * 4 + 1) }],
    ['a page file for no request', { k: 'attach', rid: '', name: 'a.txt', text: '' }],
    ['a page file without a request id', { k: 'attach', name: 'a.txt', text: '' }],
    ['a page file that is not a text file', { k: 'attach', rid: 'r', name: 'a.html', text: '' }],
    ['a page file without its text', { k: 'attach', rid: 'r', name: 'a.txt' }],
  ]);

  it('leaves out of the maps what is not a hash or a turn, and keeps the rest', () => {
    const out = parseBgToContent({
      ...init,
      delivered: { a: 'hash', b: 5 },
      reported: { a: 3, b: 0, c: '1' },
      turns: { a: 4, b: -1, [long(301)]: 2 },
      expect: { key: long(301), turn: 1 },
      chosen: ['a', '', null, 7, 'b'],
    });
    expect(out).toMatchObject({ delivered: { a: 'hash' }, reported: { a: 3 }, turns: { a: 4 }, expect: null, chosen: ['a', 'b'] });
  });

  it('waits for no reply when the awaited turn is not whole', () => {
    for (const e of [null, 'c', { turn: 1 }, { key: 'c' }, { key: 'c', turn: 0 }]) {
      expect(parseBgToContent({ ...init, expect: e })).toMatchObject({ expect: null });
    }
  });

  it('keeps at most the number of chosen chats a session holds', () => {
    const ids = Array.from({ length: MAX_CHOSEN + 5 }, (_, i) => `c${i}`);
    const out = parseBgToContent({ k: 'chosen', ids });
    expect(out).toEqual({ k: 'chosen', ids: ids.slice(0, MAX_CHOSEN) });
  });

  it('turns that are not a map are none', () => {
    expect(parseBgToContent({ k: 'turns', turns: [1, 2] })).toEqual({ k: 'turns', turns: {} });
  });
});

describe('the order of a tab and the name of a conversation', () => {
  const task = (id: string, updatedAt: number, startedAt?: number): TaskView => ({
    task: id,
    tab: 1,
    state: 'done',
    reason: null,
    cards: [],
    approval: null,
    undo: null,
    error: null,
    updatedAt,
    ...(startedAt !== undefined ? { startedAt } : {}),
  });
  const order = (list: TaskView[]): string[] => [...list].sort(newerFirst).map((t) => t.task);

  it('lists the task started last first, also when an earlier one reported later', () => {
    expect(order([task('old', 90, 10), task('new', 20, 20)])).toEqual(['new', 'old']);
  });

  it('uses the last report for a record kept from before the start was stored', () => {
    expect(order([task('a', 10), task('b', 30), task('c', 40, 20)])).toEqual(['b', 'c', 'a']);
  });

  it('keeps one order for two tasks of the same moment, however they came', () => {
    expect(order([task('a', 1), task('b', 1)])).toEqual(['b', 'a']);
    expect(order([task('b', 1), task('a', 1)])).toEqual(['b', 'a']);
    expect(order([task('a', 1), task('a', 1)])).toEqual(['a', 'a']);
  });

  it('names a conversation by the site id, and one without an id so that it cannot pass for a site id', () => {
    expect(chatKey({ chatId: 'c1', session: SESSION })).toBe('c1');
    expect(chatKey({ chatId: null, session: SESSION })).toBe(`~${SESSION}`);
  });

  it('makes a new session token that the worker takes, another each time', () => {
    const a = newSession();
    expect(a).toMatch(SESSION_PATTERN);
    expect(a).toHaveLength(22);
    expect(newSession()).not.toBe(a);
  });
});
