// @vitest-environment jsdom
/**
 * Card and approval content comes from the user's computer and from model
 * output. These tests render the components and check that hostile content
 * comes out as escaped text, never as markup.
 */
import { describe, expect, it } from 'vitest';
import { render } from './render-body.ts';
import CardItem from '../../src/ui/components/CardItem.svelte';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';
import RawText from '../../src/ui/components/RawText.svelte';
import SafeText from '../../src/ui/components/SafeText.svelte';
import PathText from '../../src/ui/components/PathText.svelte';
import LinkStatusLine from '../../src/ui/components/LinkStatusLine.svelte';
import { CARD_STATUSES, type Card } from '../../src/shared/protocol.ts';
import type { NoticeKind, TaskView } from '../../src/shared/internal.ts';
import { ALERT_LOOK, bytesText, cardStatusText, diffLines, linkStatusText, noticeAlertKind, pairFailureText, type AlertKind } from '../../src/ui/lib/text.ts';
import Alert from '../../src/ui/components/Alert.svelte';
import { GLYPHS } from '../../src/generated/glyphs.ts';
import FolderContents from '../../src/ui/components/FolderContents.svelte';
import FileContent from '../../src/ui/components/FileContent.svelte';
import { PATH_SHOWN_WHOLE, setPathStyle } from '../../src/ui/lib/visible.ts';
import type { CallPreview, FileContent as FileContentData } from '../../src/shared/protocol.ts';
import { decisionParts } from '../../src/background/state.ts';

const EVIL = '<img src=x onerror="alert(1)"><script>alert(2)</script>';

const evilCard: Card = {
  id: 'c1',
  call_id: 'c1',
  tool: `fs.read${EVIL}`,
  summary: `Read ${EVIL}`,
  status: 'done',
  reversible: true,
  detail: { kind: 'diff', text: `+${EVIL}\n-old` },
  raw: EVIL,
};

function noMarkup(html: string): void {
  expect(html).not.toContain('<script');
  expect(html).not.toContain('<img');
  expect(html).toContain('&lt;script');
}

describe('side panel rendering', () => {
  it('renders every card field as text', () => {
    const { body } = render(CardItem, { props: { card: evilCard } });
    noMarkup(body);
    for (const kind of ['text', 'list', 'error'] as const) {
      const c: Card = { ...evilCard, detail: { kind, text: EVIL, items: [EVIL] } };
      noMarkup(render(CardItem, { props: { card: c } }).body);
    }
  });

  it('renders approvals (calls, reasons, effects) as text', () => {
    const task: TaskView = {
      task: 't',
      tab: 1,
      state: 'waiting_approval',
      reason: EVIL,
      cards: [evilCard],
      approval: {
        calls: [
          {
            call_id: 'c1',
            tool: EVIL,
            summary: EVIL,
            risk: 'delete',
            reversible: false,
            reason: EVIL,
            effects: [
              { op: 'move', from: EVIL, to: EVIL },
              { op: 'delete', path: EVIL },
            ],
            preview: 'P'.repeat(43),
            contents: { files: 1, folders: 0, bytes: 1, sample: [EVIL], more: 0, complete: true },
          },
        ],
        sent: {},
      },
      undo: { pending: false, restored: 0, failed: [{ step: 1, path: EVIL, reason: EVIL }] },
      error: EVIL,
      updatedAt: 0,
    };
    const noop = (): void => undefined;
    const { body } = render(TaskPanel, { props: { task, connected: true, decide: noop, stop: noop, undo: noop } });
    noMarkup(body);
    expect(body).toContain('data-testid="approval"');
    expect(body).toContain('data-testid="stop"');
    // Both effect shapes: from and to for move, one path for delete.
    expect(body).toMatch(/data-op="move"[\s\S]*data-testid="effect-from"[\s\S]*data-testid="effect-to"/);
    expect(body).toMatch(/data-op="delete"[\s\S]*data-testid="effect-path"/);
  });

  it('names every card status with a word, skipped included', () => {
    for (const s of CARD_STATUSES) expect(cardStatusText(s)).toMatch(/^[a-z ]+$/);
    expect(cardStatusText('skipped')).toBe('skipped');
  });
});

/** Characters that must never reach the panel as themselves. */
const HIDDEN = /(?![\n\t])[\p{Cc}\u{200B}-\u{200F}\u{202A}-\u{202E}\u{2060}-\u{2069}\u{FEFF}]/u;
/** The same, less the zero-width joiner and non-joiner, which prose in several scripts needs. */
const HIDDEN_IN_PROSE = /(?![\n\t])[\p{Cc}\u{200B}\u{200E}\u{200F}\u{202A}-\u{202E}\u{2060}-\u{2069}\u{FEFF}]/u;
const HOSTILE = [
  'Rename invoice\u{202E}fdp.exe',
  'zero\u{200B}width\u{200D}join\u{FEFF}bom\u{2060}',
  'bell\u{0007} escape\u{001B}[31m nul\u{0000} del\u{007F}',
  '\u{2066}isolate\u{2069} \u{202B}embed\u{202C}',
  EVIL,
].join('\n');

function escapedOnly(html: string, strict = false): void {
  expect(html).not.toMatch(strict ? HIDDEN : HIDDEN_IN_PROSE);
  expect(html).toContain('<span class="esc" title="A hidden character, shown as its code">\\u{202E}</span>');
  expect(html).toContain('\\u{200B}');
  expect(html).toContain('\\u{7}');
  expect(html).toContain('\\u{2066}');
  noMarkup(html);
}

describe('hidden characters are shown as escapes, set apart', () => {
  it('in the raw view (the card\'s "View raw")', () => {
    const { body } = render(RawText, { props: { value: HOSTILE, testid: 'card-raw' } });
    escapedOnly(body, true);
    // The raw view also shows the joiner and the byte order mark, which prose keeps or hides.
    expect(body).toContain('\\u{200D}');
    expect(body).toContain('\\u{FEFF}');
  });

  it('in every card field', () => {
    const card: Card = { ...evilCard, tool: HOSTILE, summary: HOSTILE, detail: { kind: 'error', text: HOSTILE }, raw: HOSTILE };
    escapedOnly(render(CardItem, { props: { card } }).body);
    for (const kind of ['text', 'list', 'diff'] as const) {
      escapedOnly(render(CardItem, { props: { card: { ...card, detail: { kind, text: HOSTILE, items: [HOSTILE] } } } }).body);
    }
  });

  it('in approvals, reasons, errors and undo reports', () => {
    const task: TaskView = {
      task: 't',
      tab: 1,
      state: 'failed',
      reason: HOSTILE,
      cards: [],
      approval: {
        calls: [
          {
            call_id: 'c1',
            tool: HOSTILE,
            summary: HOSTILE,
            risk: 'overwrite',
            reversible: true,
            reason: HOSTILE,
            effects: [
              { op: 'move', from: HOSTILE, to: HOSTILE },
              { op: 'overwrite', path: HOSTILE },
            ],
            preview: 'P'.repeat(43),
            contents: { files: 1, folders: 0, bytes: 1, sample: [HOSTILE], more: 0, complete: false },
          },
        ],
        sent: {},
      },
      undo: { pending: false, restored: 0, failed: [{ step: 1, path: HOSTILE, reason: HOSTILE }] },
      error: HOSTILE,
      updatedAt: 0,
    };
    const noop = (): void => undefined;
    escapedOnly(render(TaskPanel, { props: { task, connected: true, decide: noop, stop: noop, undo: noop } }).body);
  });

  it('in safe text and paths on their own', () => {
    escapedOnly(render(SafeText, { props: { value: HOSTILE } }).body);
    escapedOnly(render(PathText, { props: { value: HOSTILE } }).body, true);
  });

  it('in messages from the app shown with the link state', () => {
    const { body } = render(LinkStatusLine, {
      props: { status: { kind: 'pairing_failed', reason: 'error', message: HOSTILE } },
    });
    escapedOnly(body);
  });
});

describe('approval buttons', () => {
  const call = {
    call_id: 'c1',
    tool: 'fs.write',
    summary: 'Write a.txt',
    risk: 'write' as const,
    reversible: true,
    reason: 'r',
    effects: [{ op: 'write' as const, path: 'C:/a.txt' }],
    preview: 'P'.repeat(43),
  };
  const noop = (): void => undefined;
  const html = (risk: 'write' | 'overwrite' | 'delete'): string =>
    render(TaskPanel, {
      props: {
        task: {
          task: 't',
          tab: 1,
          state: 'waiting_approval',
          reason: null,
          cards: [],
          approval: { calls: [{ ...call, risk }, { ...call, call_id: 'c2' }], sent: {} },
          undo: null,
          error: null,
          updatedAt: 0,
        },
        connected: true,
        decide: noop,
        stop: noop,
        undo: noop,
      },
    }).body;

  it('a write is allowed with one press; deletes and overwrites need a hold, for one call and for all', () => {
    expect(html('write')).not.toContain('data-hold');
    for (const risk of ['delete', 'overwrite'] as const) {
      const b = html(risk);
      expect(b).toMatch(/<button(?=[^>]*\sdata-hold="true")(?=[^>]*data-testid="allow-call")/);
      expect(b).toMatch(/<button(?=[^>]*\sdata-hold="true")(?=[^>]*data-testid="allow-all")/);
      expect(b).toContain(risk === 'delete' ? 'Hold to delete' : 'Hold to replace file');
    }
  });

  it('offers "Also allow for this task" only when every change shown creates something, and says what it covers', () => {
    expect(html('delete')).not.toContain('data-testid="remember-task"'); // a delete and a write
    const writes = html('write');
    expect(writes).toContain('data-testid="remember-task"');
    expect(writes).toContain('Also allow for this task: later calls of the same tool that create a new file or folder');
    const only = (risk: 'overwrite' | 'delete'): string =>
      render(TaskPanel, {
        props: {
          task: {
            task: 't',
            tab: 1,
            state: 'waiting_approval',
            reason: null,
            cards: [],
            approval: { calls: [{ ...call, risk }], sent: {} },
            undo: null,
            error: null,
            updatedAt: 0,
          },
          connected: true,
          decide: noop,
          stop: noop,
          undo: noop,
        },
      }).body;
    for (const risk of ['overwrite', 'delete'] as const) expect(only(risk)).not.toContain('remember-task');
  });
});

describe('answers sent for a request', () => {
  const preview = (id: string, risk: 'write' | 'overwrite' | 'delete'): CallPreview => ({
    call_id: id,
    tool: 'fs.write',
    summary: 's',
    risk,
    reversible: true,
    reason: 'r',
    effects: [{ op: 'write', path: 'C:/a.txt' }],
    preview: id.padEnd(43, 'P'),
  });
  const shown = [preview('w1', 'write'), preview('o1', 'overwrite'), preview('d1', 'delete'), preview('w2', 'write')];
  const calls = shown.map((c) => ({ call_id: c.call_id, preview: c.preview }));

  it('remembers for the task only the calls that create something; the others go once, in a second message', () => {
    expect(decisionParts(calls, shown, true, 'task')).toEqual([
      { calls: [calls[0], calls[3]], remember: 'task' },
      { calls: [calls[1], calls[2]], remember: 'once' },
    ]);
    expect(decisionParts(calls.slice(1, 3), shown, true, 'task')).toEqual([{ calls: calls.slice(1, 3), remember: 'once' }]);
    expect(decisionParts(calls.slice(0, 1), shown, true, 'task')).toEqual([{ calls: [calls[0]], remember: 'task' }]);
  });

  it('a deny or an answer for this time only is one message, remembering nothing', () => {
    expect(decisionParts(calls, shown, false, 'task')).toEqual([{ calls, remember: 'once' }]);
    expect(decisionParts(calls, shown, true, 'once')).toEqual([{ calls, remember: 'once' }]);
  });
});

describe('panel text helpers', () => {
  it('tags diff lines', () => {
    expect(diffLines('+a\n-b\n c\n+++ x\n--- y').map((d) => d.kind)).toEqual(['add', 'del', 'ctx', 'ctx', 'ctx']);
  });

  it('describes every link state and pairing failure in words', () => {
    expect(linkStatusText({ kind: 'app_not_found', retryInMs: 1500, found: 'nothing' })).toBe(
      'The paired Galamay app was not found. Is it running? If it is, it may be paired with another browser since: its Home screen says so. Then unpair there and pair this browser again. Trying again in 2 s.',
    );
    expect(linkStatusText({ kind: 'app_not_found', retryInMs: 1500, found: 'other_app' })).toContain('not the one this browser is paired with');
    expect(linkStatusText({ kind: 'disconnected', retryInMs: 500, found: 'needs_update' })).toContain('needs an update');
    expect(linkStatusText({ kind: 'old_pairing' })).toContain('Pair this browser with the app again');
    expect(linkStatusText({ kind: 'pairing_failed', reason: 'bad_code', message: '' })).toContain('code was not accepted');
    for (const r of ['bad_code', 'incomplete', 'app_problem', 'busy', 'pairing_closed', 'needs_update', 'interrupted'] as const) {
      expect(pairFailureText(r, 'not this')).not.toBe('not this');
    }
    // Section 2's words, going on in lower case after "Pairing failed:".
    expect(pairFailureText('bad_code', '')).toBe('the code was not accepted. Check the code the Galamay app shows.');
    expect(pairFailureText('incomplete', '')).toBe('pairing did not complete. Start pairing in the Galamay app again and type the new code.');
    // `internal` after the share: a problem of the app, never "not accepted".
    expect(pairFailureText('app_problem', 'engine text')).toBe(
      'the Galamay app had a problem and could not finish pairing. Try again; the same code still works if it has not expired.',
    );
    expect(pairFailureText('busy', '')).toBe('the Galamay app is handling other pairing attempts. Wait a few seconds and try again.');
    expect(pairFailureText('pairing_closed', '', 'none_open')).toBe('no Galamay app is waiting for a code. Start pairing in the Galamay app.');
    expect(pairFailureText('pairing_closed', '', 'expired')).toBe('the code expired. Start pairing in the Galamay app again for a new code.');
    expect(pairFailureText('pairing_closed', '', 'unfinished')).toBe(pairFailureText('incomplete', ''));
    // A cause this version does not know, or none: the general sentence, never the engine's own text.
    expect(pairFailureText('pairing_closed', 'engine text', 'melted')).toBe('pairing is not open for this code. Start pairing in the Galamay app again for a new code.');
    expect(pairFailureText('pairing_closed', 'engine text')).toBe(pairFailureText('pairing_closed', '', 'melted'));
    expect(pairFailureText('needs_update', '')).toMatch(/^Galamay needs an update/);
    expect(pairFailureText('error', 'engine says no')).toBe('engine says no');
    expect(linkStatusText({ kind: 'pairing_failed', reason: 'pairing_closed', message: '', cause: 'replaced' })).toBe(
      'Pairing failed: this code was replaced by a newer one. Type the code the Galamay app shows now.',
    );
  });

  it('words the failures after the share and a pairing not confirmed yet as section 2 does', () => {
    // Item 1: the app could not save the pairing, followed by its own message.
    expect(pairFailureText('not_saved', 'The disk is full.')).toBe('Galamay could not save the pairing. Start pairing in the Galamay app again. The disk is full.');
    const whole = 'Galamay could not save the pairing. Start pairing in the Galamay app again. The disk is full.';
    expect(pairFailureText('not_saved', whole)).toBe(whole);
    // Item 3: a peer failed the pairing check.
    expect(pairFailureText('failed_check', 'ignored')).toBe(
      'pairing did not complete: a program on this computer answered for Galamay but failed the pairing check, so nothing was paired with it. Start pairing in the Galamay app again. If this keeps happening, look for programs you do not know.',
    );
    // A first pairing cut off before it finished: never "paired" until an engine shows it kept it.
    for (const s of [
      linkStatusText({ kind: 'connecting', unconfirmed: true }),
      linkStatusText({ kind: 'app_not_found', retryInMs: 1500, found: 'nothing', unconfirmed: true }),
      linkStatusText({ kind: 'disconnected', retryInMs: 1500, found: 'nothing', unconfirmed: true }),
    ]) {
      expect(s.startsWith('Pairing not confirmed yet.')).toBe(true);
      expect(s).not.toContain('paired Galamay app');
    }
  });
});

describe('the text a call writes, in an approval', () => {
  const text = (html: string): string => html.replace(/<!--[\s\S]*?-->/g, '').replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim();
  const diff: FileContentData = {
    kind: 'diff',
    lines: [
      { op: 'gap', text: '11 unchanged lines' },
      { op: 'same', old: 12, new: 12, text: '[server]' },
      { op: 'del', old: 13, text: 'port = 8080' },
      { op: 'add', new: 13, text: 'port = 8081' },
    ],
    added: 1,
    removed: 1,
    complete: true,
  };

  it('marks added and removed lines by a sign and a word, not only colour, and shows the gap', () => {
    const { body } = render(FileContent, { props: { content: diff } });
    expect(text(body)).toContain('What it changes in the file: 1 line added, 1 line removed.');
    expect(body.match(/data-testid="content-line"/g)).toHaveLength(4);
    expect(body).toMatch(/data-op="del"[^>]*>(?:(?!<\/li>)[\s\S])*aria-hidden="true">-<\/span>/);
    expect(text(body)).toContain('Removed: port = 8080');
    expect(body).toMatch(/data-op="add"[^>]*>(?:(?!<\/li>)[\s\S])*aria-hidden="true">\+<\/span>/);
    expect(text(body)).toContain('Added: port = 8081');
    expect(text(body)).toContain('11 unchanged lines');
    expect(body).not.toContain('content-incomplete');
  });

  it('says when not all of it is shown, and that a summary is not shown line by line', () => {
    expect(text(render(FileContent, { props: { content: { ...diff, complete: false } } }).body)).toContain('Not all of it is shown');
    const summary = render(FileContent, { props: { content: { kind: 'summary', lines: [], added: 30_000, removed: 2, complete: false } } }).body;
    expect(summary).toContain('data-testid="content-summary"');
    expect(summary).not.toContain('content-line');
  });

  it('shows hostile text as plain text', () => {
    const { body } = render(FileContent, { props: { content: { kind: 'new', lines: [{ op: 'add', new: 1, text: HOSTILE }], added: 1, removed: 0, complete: true } } });
    escapedOnly(body, true);
    expect(text(body)).toContain('What it writes: 1 line in the new file.');
  });

  it('sits under the effect, above the end that must be read before the buttons unlock', () => {
    const call: CallPreview = {
      call_id: 'c3',
      tool: 'fs.edit',
      summary: 'Edit config.toml',
      risk: 'overwrite',
      reversible: true,
      reason: 'r',
      effects: [{ op: 'overwrite', path: '/home/u/config.toml' }],
      preview: 'P'.repeat(43),
      content: diff,
    };
    const noop = (): void => undefined;
    const { body } = render(TaskPanel, {
      props: {
        task: { task: 't', tab: 1, state: 'waiting_approval', reason: null, cards: [], approval: { calls: [call], sent: {} }, undo: null, error: null, updatedAt: 0 },
        connected: true,
        decide: noop,
        stop: noop,
        undo: noop,
      },
    });
    expect(body).toMatch(/data-op="overwrite"[\s\S]*data-testid="effect-path"[\s\S]*data-testid="approval-content"[\s\S]*class="end"[\s\S]*data-testid="allow-call"/);
  });
});

describe('folder contents in an approval', () => {
  const text = (html: string): string => html.replace(/<!--[\s\S]*?-->/g, '').replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim();

  it('shows counts, size, the sample, how many more, and nothing about a limit when complete', () => {
    const { body } = render(FolderContents, {
      props: { contents: { files: 214, folders: 3, bytes: 52_428_800, sample: ['a.txt', 'sub/b.txt'], more: 215, complete: true } },
    });
    expect(body).toContain('data-complete="true"');
    expect(text(body)).toContain('Inside this folder: 214 files and 3 folders, 50 MB (52,428,800 bytes) in all.');
    expect(body.match(/data-testid="contents-entry"/g)).toHaveLength(2);
    expect(text(body)).toContain('and 215 more entries not listed here.');
    expect(body).not.toContain('contents-incomplete');
  });

  it('says plainly when the count stopped at the limit', () => {
    const { body } = render(FolderContents, {
      props: { contents: { files: 100_000, folders: 0, bytes: 1, sample: [], more: 99_999, complete: false } },
    });
    expect(body).toContain('data-complete="false"');
    expect(text(body)).toContain('Inside this folder: at least 100,000 files and 0 folders, 1 byte in all.');
    expect(text(body)).toContain('The count stopped early, at the limit of 100,000 entries');
    expect(text(body)).toContain('and 99,999 more entries.');
  });

  it('escapes sample entries like every other path', () => {
    const { body } = render(FolderContents, {
      props: { contents: { files: 1, folders: 0, bytes: 0, sample: [HOSTILE], more: 0, complete: true } },
    });
    escapedOnly(body, true);
    expect(body).not.toContain('contents-more');
  });

  it('sits under the delete or move effect of the call', () => {
    const call: CallPreview = {
      call_id: 'c1',
      tool: 'fs.delete',
      summary: 'Delete old',
      risk: 'delete',
      reversible: true,
      reason: 'r',
      effects: [{ op: 'delete', path: '/home/u/old' }],
      preview: 'P'.repeat(43),
      contents: { files: 2, folders: 1, bytes: 2048, sample: ['x', 'y/z'], more: 1, complete: true },
    };
    const noop = (): void => undefined;
    const { body } = render(TaskPanel, {
      props: {
        task: { task: 't', tab: 1, state: 'waiting_approval', reason: null, cards: [], approval: { calls: [call], sent: {} }, undo: null, error: null, updatedAt: 0 },
        connected: true,
        decide: noop,
        stop: noop,
        undo: noop,
      },
    });
    expect(body).toMatch(/data-op="delete"[\s\S]*data-testid="effect-path"[\s\S]*data-testid="approval-contents"/);
    expect(text(body)).toContain('2 files and 1 folder, 2 KB (2,048 bytes) in all.');
  });

  it('writes sizes with exact bytes', () => {
    expect(bytesText(0)).toBe('0 bytes');
    expect(bytesText(1)).toBe('1 byte');
    expect(bytesText(1023)).toBe('1,023 bytes');
    expect(bytesText(1536)).toBe('1.5 KB (1,536 bytes)');
    expect(bytesText(5 * 1024 ** 3)).toBe('5 GB (5,368,709,120 bytes)');
  });
});
describe('requests in parts and long undo reports', () => {
  const noop = (): void => undefined;
  const base = { task: 't', tab: 1, state: 'waiting_approval' as const, reason: null, cards: [], undo: null, error: null, updatedAt: 0 };
  const c = (id: string): CallPreview => ({
    call_id: id,
    tool: 'fs.write',
    summary: `Write ${id}`,
    risk: 'write',
    reversible: true,
    reason: 'r',
    effects: [{ op: 'write', path: `/tmp/${id}` }],
    preview: 'P'.repeat(43),
  });
  const plain = (html: string): string => html.replace(/<!--[\s\S]*?-->/g, '').replace(/<[^>]+>/g, '').replace(/\s+/g, ' ');

  it('says when more parts of the request are still coming, and stops saying it when all are in', () => {
    const waiting = render(TaskPanel, {
      props: { task: { ...base, approval: { calls: [c('c1'), c('c2')], sent: {}, parts: { of: 3, got: [1] } } }, connected: true, decide: noop, stop: noop, undo: noop },
    }).body;
    expect(waiting).toContain('data-testid="approval-parts"');
    expect(plain(waiting)).toContain('1 of 3 parts have arrived');
    expect(plain(waiting)).toContain('Allow the 2 changes shown so far');
    expect(plain(waiting)).not.toContain('Allow all');
    const all = render(TaskPanel, {
      props: { task: { ...base, approval: { calls: [c('c1'), c('c2')], sent: {}, parts: { of: 2, got: [1, 2] } } }, connected: true, decide: noop, stop: noop, undo: noop },
    }).body;
    expect(all).not.toContain('approval-parts');
    expect(plain(all)).toContain('Allow all 2 changes');
  });

  it('a call answered from here shows as sent, never as allowed or denied, and the batch buttons answer only the rest', () => {
    const body = render(TaskPanel, {
      props: { task: { ...base, approval: { calls: [c('m1'), c('mv1'), c('d1')], sent: { m1: 'deny' } } }, connected: true, decide: noop, stop: noop, undo: noop },
    }).body;
    expect(body).toContain('data-testid="call-sent"');
    expect(plain(body)).toContain('You denied this. Waiting for the Galamay app to confirm.');
    expect(plain(body)).not.toMatch(/\b(Allowed|Denied)\b/);
    expect(plain(body)).toContain('Allow all 2 changes');
    expect(plain(body)).toContain('Deny all 2');
    expect(body.match(/data-testid="deny-call"/g)).toHaveLength(2);
  });

  it('a late answer is a plain note, without "Not done." and without a failure glyph; other refusals stay "Not done."', () => {
    const late = render(TaskPanel, {
      props: {
        task: { ...base, state: 'running', approval: null, error: 'This was already answered, perhaps in the Galamay app. Nothing was changed.', errorCode: 'not_waiting' },
        connected: true,
        decide: noop,
        stop: noop,
        undo: noop,
      },
    }).body;
    expect(late).toMatch(/data-kind="note"[^>]*data-urgent="false"[^>]*role="status"/);
    expect(plain(late)).toContain('This was already answered, perhaps in the Galamay app. Nothing was changed.');
    expect(plain(late)).not.toContain('Not done.');
    expect(plain(late)).not.toContain('not_waiting');
    const refused = render(TaskPanel, {
      props: { task: { ...base, state: 'running', approval: null, error: 'The Galamay app could not take your answer.', errorCode: 'bad_message' }, connected: true, decide: noop, stop: noop, undo: noop },
    }).body;
    expect(refused).toContain('data-kind="not_done"');
    expect(plain(refused)).toContain('Not done.');
  });

  it('counts the failed steps the report does not list', () => {
    const body = render(TaskPanel, {
      props: {
        task: { ...base, state: 'done', approval: null, undo: { pending: false, restored: 0, failed: [{ step: 1, path: '/a', reason: 'changed' }], moreFailed: 148 } },
        connected: true,
        decide: noop,
        stop: noop,
        undo: noop,
      },
    }).body;
    expect(plain(body)).toContain('Could not undo 149 changes');
    expect(plain(body)).toContain('and 148 more changes could not be undone.');
  });
});
describe('paths in the app text on Windows', () => {
  it('shows the paths an approval names with backslashes in its summary and reason, like its effects', () => {
    setPathStyle('windows');
    try {
      const call: CallPreview = {
        call_id: 'c1',
        tool: 'fs.write',
        summary: 'Create C:/Users/Public/Documents/january.txt in a read/write folder',
        risk: 'write',
        reversible: true,
        reason: 'C:/Users/Public/Documents/january.txt is new.',
        effects: [{ op: 'write', path: 'C:/Users/Public/Documents/january.txt' }],
        preview: 'P'.repeat(43),
      };
      const noop = (): void => undefined;
      const { body } = render(TaskPanel, {
        props: {
          task: { task: 't', tab: 1, state: 'waiting_approval', reason: null, cards: [], approval: { calls: [call], sent: {} }, undo: null, error: null, updatedAt: 0 },
          connected: true,
          decide: noop,
          stop: noop,
          undo: noop,
        },
      });
      expect(body).toContain('Create C:\\Users\\Public\\Documents\\january.txt in a read/write folder');
      expect(body).toContain('C:\\Users\\Public\\Documents\\january.txt is new.');
      expect(body).not.toContain('C:/Users');
    } finally {
      setPathStyle('posix');
    }
  });

  it('uses the paths the task named for its cards and its error', () => {
    setPathStyle('windows');
    try {
      const card: Card = { id: 't:1:c1', call_id: 'c1', tool: 'fs.move', summary: 'Move C:/a/b.txt to C:/c/b.txt', status: 'failed', reversible: true, detail: { kind: 'error', text: 'C:/c/b.txt exists.' } };
      const noop = (): void => undefined;
      const { body } = render(TaskPanel, {
        props: {
          task: { task: 't', tab: 1, state: 'failed', reason: null, cards: [card], approval: null, undo: null, error: 'Could not move C:/a/b.txt', updatedAt: 0, paths: ['C:/a/b.txt', 'C:/c/b.txt'] },
          connected: true,
          decide: noop,
          stop: noop,
          undo: noop,
        },
      });
      expect(body).toContain('Move C:\\a\\b.txt to C:\\c\\b.txt');
      expect(body).toContain('C:\\c\\b.txt exists.');
      expect(body).toContain('Could not move C:\\a\\b.txt');
    } finally {
      setPathStyle('posix');
    }
  });
});

describe('paths', () => {
  const plainText = (html: string): string => html.replace(/<!--[\s\S]*?-->/g, '').replace(/<[^>]+>/g, '');
  const of = (n: number): string => `/home/u/${'x'.repeat(n - '/home/u/'.length - 'f.txt'.length)}f.txt`;

  it(`are shown whole up to ${PATH_SHOWN_WHOLE} characters, the same rule as the desktop app`, () => {
    expect(PATH_SHOWN_WHOLE).toBe(160);
    const whole = render(PathText, { props: { value: of(PATH_SHOWN_WHOLE) } }).body;
    expect(of(PATH_SHOWN_WHOLE)).toHaveLength(160);
    expect(whole).not.toContain('data-cut');
    expect(plainText(whole)).not.toContain('Show all');
  });

  it('a longer one loses its middle on screen, keeps it in the document, and offers all of it', () => {
    const p = of(PATH_SHOWN_WHOLE + 1);
    const body = render(PathText, { props: { value: p } }).body;
    expect(body).toContain('data-cut="true"');
    expect(plainText(body)).toContain('Show all 161 characters');
    expect(plainText(body).replace(/Show all.*$/s, '').replace(/\s+/g, '')).toBe(p);
  });
});

describe('notices', () => {
  it('take their glyph and opening words from the kind alone', () => {
    for (const kind of Object.keys(ALERT_LOOK) as AlertKind[]) {
      const look = ALERT_LOOK[kind];
      const { body } = render(Alert, { props: { kind, text: 'Something happened.' } });
      expect(body).toContain(`data-kind="${kind}"`);
      expect(body).toContain(`${look.lead} `);
      expect(body).toContain(look.urgent ? 'role="alert"' : 'role="status"');
      if (look.glyph) {
        // The status glyph, in its palette, beside the words of its state.
        expect(body).toContain(`data-palette="${look.glyph.palette}"`);
        expect(body).toContain(GLYPHS[look.glyph.name].d16);
      } else {
        expect(body).not.toContain('<svg');
      }
    }
    // The blot only where something did not happen; the blue seal only where a rule said no.
    expect(ALERT_LOOK.not_done.glyph?.name).toBe('failed');
    expect(ALERT_LOOK.app_error.glyph?.name).toBe('failed');
    expect(ALERT_LOOK.not_passed.glyph?.name).toBe('failed');
    expect(ALERT_LOOK.not_read.glyph?.name).toBe('blocked');
    expect(ALERT_LOOK.shortened.glyph).toBeNull();
    // A plain note, as the desktop app's: no glyph, no opening words, not announced as an alert.
    expect(ALERT_LOOK.note).toEqual({ glyph: null, lead: '', urgent: false });
    expect(render(Alert, { props: { kind: 'note', text: 'Something happened.' } }).body).not.toContain('class="strong"');
  });

  it('every stored notice has a kind of alert', () => {
    const kinds: NoticeKind[] = ['oversize', 'lost', 'unreadable', 'cut'];
    expect(kinds.map(noticeAlertKind)).toEqual(['not_read', 'not_passed', 'not_passed', 'shortened']);
  });

  it('show the message as text', () => {
    noMarkup(render(Alert, { props: { kind: 'app_error', text: EVIL } }).body);
  });
});
describe('Copy', () => {
  it('a path given a Copy name has a Copy button that names what it copies', () => {
    const body = render(PathText, { props: { value: 'C:/Users/me/a.txt', testid: 'effect-path', copy: 'Copy the path' } }).body;
    expect(body).toMatch(/<button[^>]*class="text-btn sm[^"]*"[^>]*aria-label="Copy the path"[^>]*data-testid="effect-path-copy"[^>]*>Copy<\/button>/);
    expect(render(PathText, { props: { value: 'C:/Users/me/a.txt' } }).body).not.toContain('>Copy<');
  });

  it('an urgent notice has a Copy button; a plain note has none', () => {
    for (const kind of ['not_done', 'app_error', 'not_passed', 'not_read'] as const) {
      expect(render(Alert, { props: { kind, text: 'It failed', testid: 'x' } }).body).toContain('data-testid="x-copy"');
    }
    for (const kind of ['note', 'shortened'] as const) {
      expect(render(Alert, { props: { kind, text: 'Fine', testid: 'x' } }).body).not.toContain('>Copy<');
    }
  });

  it('copies the text as shown, hidden characters as their escapes, and says when the browser refused', async () => {
    const { copyText } = await import('../../src/ui/lib/clipboard.ts');
    const { displayPathText } = await import('../../src/ui/lib/visible.ts');
    const written: string[] = [];
    expect(await copyText(displayPathText('C:/a\u202eb.txt'), { writeText: (t) => (written.push(t), Promise.resolve()) })).toBe(true);
    expect(written[0]).not.toContain('\u202e');
    expect(written[0]).toContain('a');
    expect(await copyText('x', { writeText: () => Promise.reject(new Error('denied')) })).toBe(false);
    expect(await copyText('x', undefined)).toBe(false);
  });
});
