/**
 * The words the side panel and the pairing page put on a state: each says
 * what happened and what did not, so the user can tell what to do next.
 */
import { describe, expect, it } from 'vitest';
import {
  adapterStateText,
  allowLabel,
  bytesText,
  commonReason,
  durationText,
  holdText,
  limitsWords,
  linkStatusText,
  noticeAlertKind,
  pageProblemText,
  sentText,
  skipCause,
  taskLook,
  taskStateText,
  toolInfo,
  withdrawnText,
} from '../../src/ui/lib/text.ts';
import { cutEnd, nativePathsIn, piecesText, proseParts, setPathStyle } from '../../src/ui/lib/visible.ts';
import type { CallPreview, Card, CardStatus, ChatLimits } from '../../src/shared/protocol.ts';

describe('the link to the app', () => {
  it('says what it is doing, with the version only where the app named one', () => {
    expect(linkStatusText({ kind: 'connecting' })).toBe('Connecting to the Galamay app…');
    expect(linkStatusText({ kind: 'pairing' })).toBe('Pairing…');
    expect(linkStatusText({ kind: 'connected', port: 47615, pathStyle: 'windows', appVersion: '' })).toBe('Connected to the Galamay app.');
    expect(linkStatusText({ kind: 'connected', port: 47615, pathStyle: 'windows', appVersion: '1.2.3' })).toBe('Connected to the Galamay app (version 1.2.3).');
  });
});

describe('a chat page and a task', () => {
  it('names a page where the AI answers or that cannot be read', () => {
    expect(adapterStateText('busy')).toBe('The AI is answering');
    expect(adapterStateText('error')).toBe('Galamay cannot read this chat page');
  });

  it('names the list of messages when only that is missing', () => {
    expect(pageProblemText(['messages'])).toContain('cannot find the list of messages');
    expect(pageProblemText(['messages'])).not.toContain('message box');
  });

  it('calls a paused task paused', () => {
    expect(taskStateText('paused')).toBe('Paused');
    expect(taskLook('paused')).toEqual({ palette: 'paused', glyph: 'paused', word: 'paused' });
  });

  it('says of each withdrawn request that nothing was approved or denied, and why', () => {
    const words = (['ended', 'closed', 'unknown'] as const).map(withdrawnText);
    for (const w of words) expect(w).toContain('Nothing was approved or denied.');
    expect(words[0]).toContain('no longer waits');
    expect(words[1]).toContain('did not send this request again');
    expect(words[2]).toContain('no longer has the task');
  });

  it.each([
    ['replaced', 'note'],
    ['model', 'note'],
  ] as const)('shows a %s notice as a %s, not as a failure', (kind, shown) => {
    expect(noticeAlertKind(kind)).toBe(shown);
  });
});

describe('times and sizes', () => {
  it.each([
    [-5, '0 s'],
    [8999, '8 s'],
    [60_000, '1 min 0 s'],
    [192_000, '3 min 12 s'],
    [7_500_000, '2 h 5 min'],
  ])('%i ms is %s', (ms, words) => {
    expect(durationText(ms)).toBe(words);
  });

  it('gives a rounded figure and the exact bytes, without a fraction from a hundred on', () => {
    expect(bytesText(200 * 1024)).toBe('200 KB (204,800 bytes)');
    expect(bytesText(1024 ** 4)).toBe('1 TB (1,099,511,627,776 bytes)');
    expect(bytesText(3000 * 1024 ** 4)).toContain('3,000 TB (');
  });
});

describe('what a change is called', () => {
  const call = (tool: string, risk: CallPreview['risk'] = 'write'): CallPreview => ({ call_id: 'c', tool, summary: 's', risk, reversible: true, reason: 'r', effects: [], preview: 'p' });

  it.each([
    ['fs.mkdir', 'Create folder'],
    ['fs.copy', 'Copy file'],
    ['fs.anything_new', 'Allow this change'],
  ])('the button of %s says the action: %s', (tool, label) => {
    expect(allowLabel(call(tool))).toBe(label);
  });

  it('the button of a command says that it runs one', () => {
    expect(allowLabel(call('proc.run', 'run'))).toBe('Run command');
  });

  it('a held button still says to hold, also for a label it has no words for', () => {
    expect(holdText('Allow this change')).toBe('Hold to allow this change');
    expect(holdText('Format disk')).toBe('Hold to format disk');
  });

  it('a tool whose name shows nothing is called unknown', () => {
    expect(toolInfo('')).toEqual({ words: 'Unknown tool', glyph: 'file', known: false });
    expect(toolInfo('shell.exec')).toEqual({ words: 'shell.exec', glyph: 'file', known: false });
  });

  it('shares no reason between no calls', () => {
    expect(commonReason([])).toBe('');
  });

  it('tells what was sent, not what happened', () => {
    expect(sentText('deny')).toBe('You denied this. Waiting for the Galamay app to confirm.');
    expect(sentText('allow')).toBe('You allowed this. Waiting for the Galamay app to confirm.');
  });
});

describe('why a step was skipped', () => {
  const card = (id: string, callId: string, status: CardStatus, after?: string): Card => ({
    id,
    call_id: callId,
    tool: 'fs.move',
    summary: `call ${callId}`,
    status,
    reversible: false,
    ...(after !== undefined ? { skipped_after: after } : {}),
  });

  it('names the call id alone when the card does not say which step it is of', () => {
    const got = skipCause(card('odd', 'b', 'skipped', 'a'), [card('t:1:a', 'a', 'failed')]);
    expect(got).toEqual({ words: 'Not run, because an earlier call in this step did not succeed. Its call id:', summary: null, callId: 'a' });
  });

  it('does not say the earlier call was denied or failed when it was itself skipped', () => {
    const got = skipCause(card('t:1:b', 'b', 'skipped', 'a'), [card('t:1:a', 'a', 'skipped')]);
    expect(got).toEqual({ words: 'Not run, because an earlier call in this step did not succeed:', summary: 'call a', callId: 'a' });
  });

  it('names no cause for a step that ran, or names none', () => {
    expect(skipCause(card('t:1:b', 'b', 'done', 'a'), [])).toBeNull();
    expect(skipCause(card('t:1:b', 'b', 'skipped', ''), [])).toBeNull();
  });
});

describe('what a chat is allowed', () => {
  const limits = (access: ChatLimits['access']): ChatLimits => ({ access, plan: false, off: [] });

  it('says of each level what it lets run, and that it is changed in the app', () => {
    expect(limitsWords(limits('read_write'))).toMatchObject({ name: 'Read and write', off: null });
    expect(limitsWords(limits('read_write')).line).toContain('No commands');
    expect(limitsWords(limits('full')).name).toBe('Full access');
    expect(limitsWords(limits('full')).line).toContain('You change this in the Galamay app.');
  });
});

describe('text cut for the screen', () => {
  it('counts a character of two units as one', () => {
    const out = cutEnd([{ text: '\u{1D400}b', escape: false }], 2);
    expect(out).toMatchObject({ rest: [], cut: false });
  });

  it('keeps every part, the ones past the limit out of view', () => {
    const pieces = [{ text: 'ab', escape: false }, { text: '\\u{202E}', escape: true }, { text: 'cd', escape: false }];
    const out = cutEnd(pieces, 2);
    expect(out.cut).toBe(true);
    expect(piecesText(out.shown)).toBe('ab');
    expect(piecesText(out.rest)).toBe('\\u{202E}cd');
  });

  it('is not said to be cut when every character a person sees fits', () => {
    // Two code points, one character on screen.
    const piece = { text: 'e\u0301', escape: false };
    expect(cutEnd([piece], 1)).toEqual({ shown: [piece], rest: [], cut: false });
  });

  it('keeps an escape at the start and at the end of one line, with the space around it gone', () => {
    expect(piecesText(proseParts(' \u202E a \u202E ', true))).toBe('\\u{202E} a \\u{202E}');
    expect(piecesText(proseParts('\u202Ea\u202E', true))).toBe('\\u{202E}a\\u{202E}');
  });

  it('turns no separators for a path without any, or for no path', () => {
    setPathStyle('windows');
    expect(nativePathsIn('read/write in a/b', [null, undefined, 'readme', 'a/b'])).toBe('read/write in a\\b');
    setPathStyle('posix');
  });
});
