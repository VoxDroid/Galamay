/** The background's routing of "Attach a page": to the chat page, and its answer back. */
import { describe, expect, it } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { PageAttaches, type AttachDeps } from '../../src/background/page-attach.ts';
import type { BgToContent } from '../../src/shared/internal.ts';

function routing(over: Partial<AttachDeps> = {}) {
  const sent: Array<[number, BgToContent]> = [];
  const answers: Array<string | null> = [];
  let n = 0;
  const deps: AttachDeps = {
    tab: () => ({ live: true, provider: { name: 'Chat', attach: 'generic' } }),
    taskRuns: () => false,
    messageWaits: () => false,
    send: (tab, msg) => {
      sent.push([tab, msg]);
      return true;
    },
    newId: () => `r${String(++n)}`,
    ...over,
  };
  const p = new PageAttaches(deps);
  const attach = (tab = 7): void => p.attach(tab, 'page.txt', 'text', (e) => answers.push(e));
  return { p, attach, sent, answers };
}

describe('routing', () => {
  it('sends the file to the chat page and gives its answer to the panel, once', () => {
    const r = routing();
    r.attach();
    expect(r.sent).toEqual([[7, { k: 'attach', rid: 'r1', name: 'page.txt', text: 'text' }]]);
    r.p.result(8, 'r1', null);
    r.p.result(7, 'other', null);
    expect(r.answers).toEqual([]);
    r.p.result(7, 'r1', null);
    r.p.result(7, 'r1', 'again');
    expect(r.answers).toEqual([null]);
  });

  it.each<[string, Partial<AttachDeps>, string]>([
    ['no such chat', { tab: () => undefined }, ATTACH_WORDS.page],
    ['the page is gone', { tab: () => ({ live: false, provider: { name: 'Chat', attach: 'generic' } }) }, ATTACH_WORDS.page],
    ['a site that takes no files', { tab: () => ({ live: true, provider: { name: 'Chat', attach: 'none' } }) }, ATTACH_WORDS.notTaken('Chat', [])],
    ['a task runs', { taskRuns: () => true }, ATTACH_WORDS.running],
    ['a message of Galamay’s waits', { messageWaits: () => true }, ATTACH_WORDS.waiting],
  ])('refuses, sending nothing: %s', (_, over, why) => {
    const r = routing(over);
    r.attach();
    expect(r.sent).toEqual([]);
    expect(r.answers).toEqual([why]);
  });

  it('says so when the page cannot be reached or goes away before it answers', () => {
    const unreachable = routing({ send: () => false });
    unreachable.attach();
    expect(unreachable.answers).toEqual([ATTACH_WORDS.page]);
    const r = routing();
    r.attach(7);
    r.attach(9);
    r.p.left(7);
    expect(r.answers).toEqual([ATTACH_WORDS.page]);
    r.p.result(7, 'r1', null);
    r.p.result(9, 'r2', null);
    expect(r.answers).toEqual([ATTACH_WORDS.page, null]);
  });
});
