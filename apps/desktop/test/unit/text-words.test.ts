// The sentences and paths the window makes itself (text.ts), at the cases the
// screens rarely meet: other systems, other languages, a part that is missing.
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  RULE_WORDS,
  SCHEDULE_WORDS,
  SITES_WORDS,
  pairingClosedText,
  exampleFolder,
  holdText,
  hookLine,
  lastRunWords,
  nativePath,
  proseParts,
  ruleText,
  scheduleWords,
  setPathStyle,
  startFolderNotFullPath,
  tagWords,
} from '../../src/lib/text.ts';
import { preview } from './helpers.ts';

afterEach(() => {
  setPathStyle('posix');
  vi.unstubAllGlobals();
});

describe('paths and examples as this system writes them', () => {
  it('leave a path alone where the system writes it with /', () => {
    expect(nativePath('/home/me/a b.txt')).toBe('/home/me/a b.txt');
    setPathStyle('windows');
    expect(nativePath('C:/Users/me/a b.txt')).toBe('C:\\Users\\me\\a b.txt');
  });

  it('give an example folder a person of this system would type', () => {
    expect(startFolderNotFullPath()).toContain('/home/projects/notes');
    expect(exampleFolder()).toBe('/home/you/Documents');
    vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)' });
    expect(exampleFolder()).toBe('/Users/you/Documents');
    setPathStyle('windows');
    expect(exampleFolder()).toBe('C:\\Users\\you\\Documents');
    expect(startFolderNotFullPath()).toContain('C:\\Projects\\notes');
    expect(RULE_WORDS.nameHelp()).toContain('C:/Tools/lint.exe');
    setPathStyle('posix');
    expect(RULE_WORDS.nameHelp()).toContain('/usr/local/bin/lint');
  });
});

describe('the few words for what a call would do', () => {
  const call = (summary: string, effects: { op: 'move' | 'copy' | 'delete'; path?: string; from?: string; to?: string }[]) =>
    preview({ summary, effects });

  it('names a copy that keeps its name by the folder it goes into', () => {
    const c = call('Copy /home/me/a.txt to /home/me/keep/a.txt', [{ op: 'copy', from: '/home/me/a.txt', to: '/home/me/keep/a.txt' }]);
    expect(tagWords(c)).toBe('Copy a.txt into keep');
  });

  it('keeps a path that is only a name as it is', () => {
    expect(tagWords(call('Delete notes.txt', [{ op: 'delete', path: 'notes.txt' }]))).toBe('Delete notes.txt');
  });
});

describe('text shown on one line', () => {
  it('is nothing for nothing', () => {
    expect(proseParts('', true)).toEqual([]);
    expect(proseParts('  \n  ', true)).toEqual([]);
  });

  it('keeps a hidden character at either end as a marked escape', () => {
    const parts = proseParts('\u{202E} hi \u{200B}', true);
    expect(parts[0]).toMatchObject({ escape: true, text: '\\u{202E}' });
    expect(parts.at(-1)).toMatchObject({ escape: true, text: '\\u{200B}' });
  });
});

describe('sentences with a part that may be missing', () => {
  it('says why a pairing code stopped working when a browser paired with it', () => {
    expect(pairingClosedText({ cause: 'paired', reason: 'x' })).toBe('A browser paired with this code.');
  });

  it('says what a held button does even for a label it has no sentence for', () => {
    expect(holdText('Delete')).not.toBe('');
    expect(holdText('Empty The Bin')).toBe('Hold to empty the bin');
  });

  it('states a rule with each argument told apart', () => {
    const rule = (scope: 'exact' | 'prefix' | 'any', args: string[]) => ruleText({ program: 'git', scope, args });
    expect(rule('exact', [])).toBe('git with no arguments');
    expect(rule('exact', ['status'])).toBe('git status');
    // A space, a quotation mark and an empty argument cannot be read as two, or as none.
    expect(rule('exact', ['a b', 'say "x"', ''])).toBe('git "a b" "say \\"x\\"" ""');
    expect(rule('prefix', ['log'])).toBe('git log and anything after');
    expect(rule('any', [])).toBe('git with any arguments');
  });

  it('says when a hook runs', () => {
    expect(hookLine({ when: 'before', tools: ['fs.write'], timeout_secs: 5 })).toBe('before fs.write, at most 5 s');
    expect(hookLine({ when: 'after', tools: ['fs.write', 'fs.delete'], timeout_secs: 5 })).toBe('after fs.write, fs.delete, at most 5 s');
  });

  it('says whether a site looked as expected', () => {
    expect(SITES_WORDS.lastCheck(true, 'Today 10:00')).toContain('looks as expected');
    expect(SITES_WORDS.lastCheck(false, 'Today 10:00')).toContain('does not look the way');
  });

  it('names a scheduled prompt that is gone, and a schedule time that cannot be read', () => {
    expect(SCHEDULE_WORDS.gone('Weekly report')).toContain('"Weekly report" is not among your saved prompts');
    expect(scheduleWords({ kind: 'once', at: 'some day' })).toBe('Once, some day');
  });

  it('says what a schedule last did, with the reason only where there is one', () => {
    const at = Date.UTC(2026, 0, 5, 12);
    for (const [result, word] of [
      ['sent', 'Sent'],
      ['missed', 'Missed'],
      ['failed', 'Failed'],
    ] as const) {
      const bare = lastRunWords({ at, result }, new Date(at));
      const why = lastRunWords({ at, result, why: 'the chat was busy' }, new Date(at));
      expect(bare.startsWith(`${word} Today`)).toBe(true);
      expect(bare.endsWith('.')).toBe(true);
      expect(why).toContain(': the chat was busy.');
      expect(bare).not.toContain(': the chat');
    }
  });
});

describe('dates and times in another language', () => {
  it('are written the way that language writes them', async () => {
    vi.resetModules();
    const words = await import('../../src/generated/i18n/tr.ts');
    words.setLanguage('de', {}, []);
    const de = await import('../../src/lib/text.ts');
    const at = new Date(2026, 4, 3, 15, 30).getTime() / 1000;
    const far = new Date(2026, 6, 20);
    // German: the month by its German name, the hour of 24.
    expect(de.when(at, far)).toBe('3. Mai 2026 15:30');
    words.setLanguage('en', {}, []);
    vi.resetModules();
  });
});
