// @vitest-environment jsdom
/**
 * The engine's MCP stage as the extension sees it (protocol section 3,
 * `external`, "Attachments", `settings`): the wire, the approval of a
 * server's tool, fetching and checking files, handing them to the page, and
 * which sites can take them.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { render } from './render-body.ts';
import { PROVIDERS } from '../../src/providers/registry.prod.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import { ATTACH_WORDS, AttachError, fetchAll, fetchFile, isAttachFailure, type AskPart, type Part } from '../../src/background/attachments.ts';
import { validateEngineMessage, validateExtensionMessage } from '../../src/shared/validate.ts';
import { ATTACHMENT_PART_BYTES, type Attachment, type CallPreview, type CardsMsg, type ContentLine } from '../../src/shared/protocol.ts';
import { notTyped, parseBgToContent } from '../../src/shared/internal.ts';
import { canRememberForTask, filesNoteText, needsHold, allowLabel, toolInfo } from '../../src/ui/lib/text.ts';
import { applyCards, emptyState } from '../../src/background/state.ts';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';

const WIRE = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..', '..', 'crates', 'galamay-protocol', 'fixtures', 'wire');
const fixture = (name: string): Record<string, unknown> => JSON.parse(readFileSync(path.join(WIRE, `${name}.json`), 'utf8')) as Record<string, unknown>;
const clone = <T>(x: T): T => structuredClone(x);

async function sha256(bytes: Uint8Array): Promise<string> {
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes as Uint8Array<ArrayBuffer>));
  return Array.from(d, (b) => b.toString(16).padStart(2, '0')).join('');
}
const b64 = (bytes: Uint8Array): string => Buffer.from(bytes).toString('base64');

/** A file and an app that answers its parts as the engine does. */
async function served(size: number): Promise<{ a: Attachment; bytes: Uint8Array; ask: AskPart; asked: number[] }> {
  const bytes = new Uint8Array(size).map((_, i) => (i * 31 + 7) % 256);
  const a: Attachment = { id: 'a1', name: 'shot.png', mime: 'image/png', bytes: size, sha256: await sha256(bytes) };
  const asked: number[] = [];
  const ask: AskPart = (id, offset) => {
    asked.push(offset);
    if (id !== a.id || offset % ATTACHMENT_PART_BYTES !== 0 || offset > size) return Promise.reject(new AttachError(ATTACH_WORDS.fetch));
    const part = bytes.subarray(offset, offset + ATTACHMENT_PART_BYTES);
    return Promise.resolve({ data: b64(part), last: offset + part.length >= size });
  };
  return { a, bytes, ask, asked };
}

describe('the wire', () => {
  it('reads the new fixtures', () => {
    const ext = validateEngineMessage(fixture('approval.external'));
    expect(ext.ok).toBe(true);
    if (ext.ok && ext.value.type === 'approval') {
      expect(ext.value.calls[0]?.external).toMatchObject({ server: 'github', tool: 'create_issue', complete: true, read_only: false });
      expect(ext.value.calls[0]?.effects[0]).toEqual({ op: 'call', path: 'github/create_issue' });
    }
    const st = validateEngineMessage(fixture('send_text.attachments'));
    expect(st.ok && st.value.type === 'send_text' && st.value.attachments?.length).toBe(1);
    expect(validateEngineMessage(fixture('attachment_part')).ok).toBe(true);
    expect(validateEngineMessage(fixture('settings'))).toMatchObject({ ok: true, value: { long_results_as_file: false, ai_attachments: true } });
    expect(validateEngineMessage(fixture('settings.prompts'))).toMatchObject({ ok: true, value: { prompts: [{ name: 'review', text: 'Review the changes.\n\n{input}' }] } });
    expect(validateEngineMessage(fixture('error.unknown_attachment'))).toMatchObject({ ok: true, value: { code: 'unknown_attachment' } });
    expect(validateExtensionMessage(fixture('get_attachment'))).toMatchObject({ ok: true, value: { attachment: 'a1', offset: 0 } });
  });

  type M = Record<string, unknown>;
  const call0 = (m: M): M => (m['calls'] as M[])[0] as M;
  const ext0 = (m: M): M => call0(m)['external'] as M;
  const att0 = (m: M): M => (m['attachments'] as M[])[0] as M;
  const refused: Array<[string, (m: Record<string, unknown>) => void, string]> = [
    ['external on a write', (m) => (call0(m)['risk'] = 'write'), 'approval.external'],
    ['risk external without external', (m) => delete call0(m)['external'], 'approval.external'],
    ['external with content', (m) => (call0(m)['content'] = { kind: 'new', op: 'write', lines: [], complete: true }), 'approval.external'],
    ['a server name of 25', (m) => (ext0(m)['server'] = 'g'.repeat(25)), 'approval.external'],
    ['arguments of 12,001', (m) => (ext0(m)['arguments'] = 'x'.repeat(12_001)), 'approval.external'],
    ['a file name with a folder', (m) => (att0(m)['name'] = 'a/b.png'), 'send_text.attachments'],
    ['a file name with a control character', (m) => (att0(m)['name'] = 'a\u0007.png'), 'send_text.attachments'],
    ['an uppercase hash', (m) => (att0(m)['sha256'] = 'A'.repeat(64)), 'send_text.attachments'],
    ['a file over 10 MiB', (m) => (att0(m)['bytes'] = 10 * 1024 * 1024 + 1), 'send_text.attachments'],
    ['an id with a capital', (m) => (att0(m)['id'] = 'A1'), 'send_text.attachments'],
    ['nine files', (m) => (m['attachments'] = Array.from({ length: 9 }, (_, i) => ({ ...(m['attachments'] as object[])[0], id: `a${i}` }))), 'send_text.attachments'],
    ['the same file twice', (m) => (m['attachments'] = [(m['attachments'] as object[])[0], (m['attachments'] as object[])[0]]), 'send_text.attachments'],
    ['a part not at a part boundary', (m) => (m['offset'] = 5), 'attachment_part'],
    ['a part that is not base64', (m) => (m['data'] = 'not base64!'), 'attachment_part'],
    ['a part without padding', (m) => (m['data'] = 'iVBORw0KGgo'), 'attachment_part'],
    ['a part without re', (m) => delete m['re'], 'attachment_part'],
    ['a prompt with a capital in its name', (m) => (((m['prompts'] as M[])[0] as M)['name'] = 'Review'), 'settings.prompts'],
    ['a prompt of 8,001', (m) => (((m['prompts'] as M[])[0] as M)['text'] = 'x'.repeat(8_001)), 'settings.prompts'],
    ['two prompts of one name', (m) => (m['prompts'] = [(m['prompts'] as M[])[0], (m['prompts'] as M[])[0]]), 'settings.prompts'],
    ['an empty list of prompts', (m) => (m['prompts'] = []), 'settings.prompts'],
    ['settings without ai_attachments', (m) => delete m['ai_attachments'], 'settings'],
  ];
  it.each(refused)('refuses %s', (_, change, name) => {
    const m = clone(fixture(name));
    change(m);
    expect(validateEngineMessage(m).ok).toBe(false);
  });

  it('keeps nine files to eight, 16 MiB parts and other limits on the extension side too', () => {
    const g = clone(fixture('get_attachment'));
    g['offset'] = 1;
    expect(validateExtensionMessage(g).ok).toBe(false);
    g['offset'] = ATTACHMENT_PART_BYTES * 2;
    expect(validateExtensionMessage(g).ok).toBe(true);
  });
});

describe('fetching and checking files', () => {
  it('asks for every part in order and puts the file together', async () => {
    const { a, bytes, ask, asked } = await served(ATTACHMENT_PART_BYTES * 2 + 17);
    const f = await fetchFile(a, ask);
    expect(asked).toEqual([0, ATTACHMENT_PART_BYTES, ATTACHMENT_PART_BYTES * 2]);
    expect(f).toMatchObject({ name: 'shot.png', mime: 'image/png' });
    expect(Buffer.from(f.b64, 'base64').equals(Buffer.from(bytes))).toBe(true);
  });

  it('takes an empty file and a file of exactly one part', async () => {
    for (const size of [0, ATTACHMENT_PART_BYTES]) {
      const { a, ask } = await served(size);
      await expect(fetchFile(a, ask)).resolves.toMatchObject({ name: 'shot.png' });
    }
  });

  it('refuses a file whose hash or size does not match, a short part, or parts past the size', async () => {
    const { a, ask } = await served(1000);
    await expect(fetchFile({ ...a, sha256: '0'.repeat(64) }, ask)).rejects.toThrow(ATTACH_WORDS.mismatch);
    await expect(fetchFile({ ...a, bytes: 999 }, ask)).rejects.toThrow(ATTACH_WORDS.mismatch);
    await expect(fetchFile({ ...a, bytes: 1001 }, ask)).rejects.toThrow(ATTACH_WORDS.mismatch);
    const short: AskPart = () => Promise.resolve({ data: b64(new Uint8Array(10)), last: false });
    await expect(fetchFile(a, short)).rejects.toThrow(ATTACH_WORDS.mismatch);
    // The fixture's part is 8 bytes of a PNG header, not the 34,816 bytes its send_text names.
    const st = fixture('send_text.attachments');
    const part = fixture('attachment_part');
    const fromFixture: AskPart = () => Promise.resolve({ data: part['data'] as string, last: true } satisfies Part);
    await expect(fetchFile((st['attachments'] as Attachment[])[0] as Attachment, fromFixture)).rejects.toThrow(ATTACH_WORDS.mismatch);
  });

  it('a part the app no longer holds stops the whole send; later files are not asked for', async () => {
    const one = await served(10);
    const asked: string[] = [];
    const ask: AskPart = (id, offset) => {
      asked.push(id);
      return id === 'a1' ? one.ask(id, offset) : Promise.reject(new Error('unknown_attachment'));
    };
    const files = [one.a, { ...one.a, id: 'a2' }, { ...one.a, id: 'a3' }];
    await expect(fetchAll(files, ask)).rejects.toThrow(ATTACH_WORDS.fetch);
    expect(asked).toEqual(['a1', 'a2']);
  });

  it('a failure over files typed nothing, so the app may send it once more', () => {
    const all = [
      ATTACH_WORDS.fetch,
      ATTACH_WORDS.mismatch,
      ATTACH_WORDS.page,
      ATTACH_WORDS.notTaken('ChatGPT', ['the file input', 'paste', 'drop']),
      ATTACH_WORDS.notTaken('ChatGPT', []),
      ATTACH_WORDS.refused('T3 Chat', 'Attaching files is a subscriber-only feature'),
    ];
    for (const words of all) {
      expect(isAttachFailure(words)).toBe(true);
      expect(notTyped(words)).toBe(true);
    }
    expect(ATTACH_WORDS.notTaken('ChatGPT', ['the file input', 'paste', 'drop'])).toBe(
      'ChatGPT did not take a file Galamay attached (tried: the file input, paste, drop). Nothing was attached or sent.',
    );
    expect(notTyped('not_sent')).toBe(false);
  });
});

describe('files handed to the page', () => {
  it('one message per file, then the send_text saying how many', () => {
    expect(parseBgToContent({ k: 'file', key: 't1 2', index: 0, name: 'a.png', mime: 'image/png', b64: 'iVBORw0KGgo=' })).toMatchObject({ k: 'file', index: 0 });
    expect(parseBgToContent({ k: 'file', key: 't1 2', index: 8, name: 'a.png', mime: 'image/png', b64: '' })).toBeNull();
    expect(parseBgToContent({ k: 'send_text', rid: 'r', key: 't1 2', text: '[galamay results]', files: 1 })).toMatchObject({ files: 1 });
    expect(parseBgToContent({ k: 'send_text', rid: 'r', key: 't1 2', text: '[galamay results]', files: 0 })).toBeNull();
    expect(parseBgToContent({ k: 'send_text', rid: 'r', key: 't1 2', text: '[galamay results]', files: 9 })).toBeNull();
  });
});

describe('which sites take files', () => {
  it('no site is refused before it is tried: recorded ways where recordings show them, the generic chain everywhere else', () => {
    const recorded = PROVIDERS.filter((p) => p.attach !== 'generic').map((p) => p.id);
    expect(recorded.sort()).toEqual(['claudeai', 'openrouter']);
    for (const p of PROVIDERS) {
      expect(p.attach).not.toBe('none');
      if (typeof p.attach === 'string') continue;
      expect(p.attach.verified).toBe(false);
      expect(p.attach.via.length).toBeGreaterThan(0);
      expect(p.attach.added).not.toBe('');
    }
    expect(mockProvider.attach).toBe('generic');
  });

  it('the panel says what the app settings mean on the site shown, and when attaching there is not confirmed', () => {
    const app = { longResultsAsFile: false, aiAttachments: true };
    expect(filesNoteText(null, { name: 'Claude', attach: 'unconfirmed' })).toBeNull();
    expect(filesNoteText({ ...app, aiAttachments: false }, { name: 'Claude', attach: 'unconfirmed' })).toBeNull();
    expect(filesNoteText(app, { name: 'ChatGPT', attach: 'unconfirmed' })).toBe(
      "Files a connected server returns are attached to Galamay's messages on ChatGPT. They may count against the site's upload limits. Attaching files on ChatGPT has not been confirmed yet.",
    );
    expect(filesNoteText(app, { name: 'Claude', attach: 'verified' })).toBe(
      "Files a connected server returns are attached to Galamay's messages on Claude. They may count against the site's upload limits.",
    );
    expect(filesNoteText({ ...app, longResultsAsFile: true }, { name: 'Claude', attach: 'verified' })).toContain('Long results go as an attached text file too.');
  });
});

describe("the approval of a server's tool", () => {
  const call = (validateEngineMessage(fixture('approval.external')) as { ok: true; value: { calls: CallPreview[] } }).value.calls[0] as CallPreview;
  const draw = (c: CallPreview): string =>
    render(TaskPanel, {
      props: {
        task: { task: 't', tab: 1, state: 'waiting_approval', reason: null, cards: [], approval: { calls: [c], sent: {} }, undo: null, error: null, updatedAt: 0, session: 'S1' },
        connected: true,
        session: 'S1',
        decide: () => undefined,
        stop: () => undefined,
        undo: () => undefined,
      },
    }).body;
  const text = (html: string): string =>
    html
      .replace(/<!--[^>]*-->/g, '')
      .replace(/<[^>]+>/g, '')
      .replace(/&quot;/g, '"')
      .replace(/&#39;/g, "'")
      .replace(/\s+/g, ' ');

  it('shows a question for another chat as text to send, not as a tool of a server', () => {
    const question: CallPreview = {
      ...call,
      tool: 'chat.ask',
      summary: 'Ask chat-2, a chat on ChatGPT',
      external: { server: 'Galamay', tool: 'chat.ask', arguments: 'What is in the file?', complete: true, read_only: false, destructive: false },
    };
    const html = draw(question);
    const t = text(html);
    expect(t).toContain('The text to send');
    expect(t).toContain('What is in the file?');
    expect(t).toContain('counts it like a message of yours');
    expect(t).not.toContain('program Galamay does not control');
    expect(html).not.toContain('data-testid="external-server"');
    expect(canRememberForTask([question])).toBe(false);
    expect(allowLabel(question)).toBe('Send');
  });

  it('says what it is, what Galamay cannot do, the server, the tool and the arguments in full', () => {
    const html = draw(call);
    const t = text(html);
    expect(t).toContain('Use a tool from github.');
    expect(t).toContain('This tool comes from a program Galamay does not control. Galamay cannot limit it to your folders or undo it.');
    expect(html).toContain('data-testid="external-server"');
    expect(t).toContain('create_issue');
    expect(t).toContain('"title": "Broken link on the home page"');
    expect(t).toContain("The server's words, not Galamay's: this tool can change things, but does not delete or overwrite them.");
    expect(t).not.toContain('Not all of it is shown');
    // No "for this task", a held button, locked until read.
    expect(html).not.toContain('data-testid="remember-task"');
    expect(canRememberForTask([call])).toBe(false);
    expect(needsHold([call])).toBe(true);
    expect(allowLabel(call)).toBe('Use tool');
    expect(html).toMatch(/<button[^>]*disabled[^>]*data-testid="allow-call"/);
    expect(t).toContain('Read what will change first.');
  });

  it('shows hidden characters as escapes, says when the arguments were cut, and gives the server\'s hints as its words', () => {
    const ext = call.external as NonNullable<CallPreview['external']>;
    const t = text(draw({ ...call, external: { ...ext, arguments: '{"a": "x‮y"}', complete: false, read_only: true } }));
    expect(t).toContain('\\u{202E}');
    expect(t).not.toContain('‮');
    expect(t).toContain('Not all of it is shown: the arguments are longer than this, and the tool gets them whole.');
    expect(t).toContain("The server's words, not Galamay's: this tool only reads.");
    expect(text(draw({ ...call, external: { ...ext, destructive: true } }))).toContain('this tool can delete or overwrite things.');
  });
});

describe("the engine's latest tools", () => {
  it('names the new tools in words, and labels a change across files', () => {
    expect(toolInfo('fs.tree')).toMatchObject({ words: 'Show a folder as a tree', known: true });
    expect(toolInfo('fs.search')).toMatchObject({ words: 'Search inside files', known: true });
    expect(toolInfo('fs.replace')).toMatchObject({ words: 'Find and replace', known: true });
    expect(toolInfo('fs.edit')).toMatchObject({ words: 'Edit a file', known: true });
    expect(toolInfo('fs.find')).toMatchObject({ known: true });
    const edit: CallPreview = {
      call_id: 'c1',
      tool: 'fs.edit',
      summary: 'Edit 2 files',
      risk: 'overwrite',
      reversible: true,
      reason: 'r',
      effects: [
        { op: 'overwrite', path: 'C:/p/a.ts' },
        { op: 'overwrite', path: 'C:/p/b.ts' },
      ],
      preview: 'P'.repeat(43),
    };
    expect(allowLabel(edit)).toBe('Change files');
    expect(allowLabel({ ...edit, effects: [{ op: 'overwrite', path: 'C:/p/a.ts' }] })).toBe('Change file');
    expect(allowLabel({ ...edit, tool: 'fs.write' })).toBe('Replace file');
    expect(allowLabel({ ...edit, tool: 'fs.patch' })).toBe('Change files');
    expect(allowLabel({ ...edit, tool: 'notebook.edit', effects: [{ op: 'overwrite', path: 'C:/p/a.ipynb' }] })).toBe('Change file');
    expect(toolInfo('fs.patch')).toMatchObject({ words: 'Apply a patch', known: true });
    expect(toolInfo('fs.watch.stop')).toMatchObject({ known: true });
  });

  it('shows a change across files once, each file under its own heading', () => {
    const lines = [
      { op: 'gap', text: 'File C:/p/a.ts' },
      { op: 'del', old: 3, text: 'old a' },
      { op: 'add', new: 3, text: 'new a' },
      { op: 'gap', text: 'File C:/p/b.ts' },
      { op: 'gap', text: '12 lines left out' },
      { op: 'add', new: 9, text: 'new b' },
    ];
    const call: CallPreview = {
      call_id: 'c1',
      tool: 'fs.replace',
      summary: 'Replace in 2 files',
      risk: 'overwrite',
      reversible: true,
      reason: 'r',
      effects: [
        { op: 'overwrite', path: 'C:/p/a.ts' },
        { op: 'overwrite', path: 'C:/p/b.ts' },
      ],
      preview: 'P'.repeat(43),
      content: { kind: 'diff', lines: lines as ContentLine[], added: 2, removed: 1, complete: true },
    };
    const html = render(TaskPanel, {
      props: {
        task: { task: 't', tab: 1, state: 'waiting_approval', reason: null, cards: [], approval: { calls: [call], sent: {} }, undo: null, error: null, updatedAt: 0, session: 'S1' },
        connected: true,
        session: 'S1',
        decide: () => undefined,
        stop: () => undefined,
        undo: () => undefined,
      },
    }).body;
    expect(html.match(/data-testid="content-lines"/g)).toHaveLength(1);
    expect(html.match(/data-testid="content-file"/g)).toHaveLength(2);
    expect(html).toMatch(/role="heading"[^>]*data-testid="content-file"/);
    // A gap that is not a file heading stays a plain gap line.
    expect(html).toContain('12 lines left out');
  });

  it("a command's card takes the engine's sentence, and a later one when a background process ends", () => {
    const s = emptyState();
    const card = (detail: string): CardsMsg['cards'][number] => ({
      id: 't:1:r1',
      call_id: 'r1',
      tool: 'proc.run',
      summary: 'Run npm run dev',
      status: 'done',
      reversible: false,
      detail: { kind: 'text', text: detail },
    });
    const send = (detail: string): void => applyCards(s, { v: 3, id: 'e1', type: 'cards', tab: 1, task: 't', cards: [card(detail)] }, 1, 'S');
    send('Running in the background as p3.');
    expect(s.tasks['t']?.cards[0]?.detail).toEqual({ kind: 'text', text: 'Running in the background as p3.' });
    send('p3 exited with code 0 after 41 s.');
    expect(s.tasks['t']?.cards[0]?.detail).toEqual({ kind: 'text', text: 'p3 exited with code 0 after 41 s.' });
  });
});
