/**
 * Helpers for the provider tests: a recorded page (a sanitized fixture from
 * test/fixtures/providers) put into the jsdom document at a chosen address,
 * and an adapter that records what it reports.
 */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { ChatAdapter, type Reply, type UserSendFailure } from '../../src/content/adapter.ts';
import { readReply } from '../../src/content/extract.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';

const FIXTURES = join(import.meta.dirname, '../fixtures/providers');

export const CALL = '{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/Users/me/Downloads"}}]}';
export const ESCAPES = String.raw`{"a":"line1\nline2","b":"<b>&amp;</b>"}`;
export const NUMBERS = Array.from({ length: 120 }, (_, i) => String(i + 1)).join('\n');
export const UNTAGGED = '```\nalpha\n[galamay results]\nomega\n```';
/** A made-up conversation id in the form these sites use. */
export const UUID = '11111111-2222-4333-8444-555555555555';

/** A request with one long line, as a site must give it back: backslashes, markup and an entity as literal text. */
export const LONG_CALL =
  String.raw`{"id":"x1","tool":"fs.write","args":{"path":"C:\\test\\a.txt","content":"line 1\nline 2\t<b>&amp;</b> ` +
  Array.from({ length: 300 }, (_, i) => String(i + 1)).join(' ') +
  '"}}';

/** Puts a fixture page into the test document at `path`. `date` is the day the site's page was recorded. */
export function load(site: string, state: string, path: string, date = '2026-12-09'): void {
  const html = readFileSync(join(FIXTURES, site, `${date}-${state}.html`), 'utf8');
  const parsed = new DOMParser().parseFromString(html, 'text/html');
  document.body.replaceChildren(...Array.from(parsed.body.childNodes).map((n) => document.importNode(n, true)));
  history.replaceState(null, '', path);
}

export function $(sel: string): HTMLElement {
  const e = document.querySelector<HTMLElement>(sel);
  if (!e) throw new Error(`missing ${sel}`);
  return e;
}

/** The text of every reply on the page, read as the spec says. */
export function replies(spec: ProviderSpec): string[] {
  return Array.from(document.querySelectorAll(spec.assistantMessage)).map((el) => readReply(el, spec));
}

export async function flush(): Promise<void> {
  for (let i = 0; i < 30; i++) await Promise.resolve();
}

export interface Started {
  a: ChatAdapter;
  done: Reply[];
  expects: number[];
  users: Array<[string, number]>;
  blocked: UserSendFailure[];
}

let current: ChatAdapter | null = null;

export function start(spec: ProviderSpec): Started {
  const done: Reply[] = [];
  const expects: number[] = [];
  const users: Array<[string, number]> = [];
  const blocked: UserSendFailure[] = [];
  const a = new ChatAdapter(spec, window, {
    onDone: (d) => done.push(d),
    onExpect: (t) => expects.push(t),
    onUserMessage: (t, turn) => users.push([t, turn]),
    onUserSendFailed: (reason) => blocked.push(reason),
  });
  a.start();
  current = a;
  return { a, done, expects, users, blocked };
}

/** Stops the adapter of the last `start`. */
export function stop(): void {
  current?.dispose();
  current = null;
}

/**
 * A rich editor stand-in for the browser's own insertion: `insertText`
 * writes one paragraph per line, `delete` empties it. `onChange` runs after
 * each change. Returns the editor's lines.
 */
export function proseMirror(editor: HTMLElement, onChange: (text: string) => void): { lines: string[]; seen: string[] } {
  const lines: string[] = [''];
  const seen: string[] = [];
  const render = (): void => {
    editor.replaceChildren(
      ...lines.map((l) => {
        const p = document.createElement('p');
        p.append(l === '' ? document.createElement('br') : document.createTextNode(l));
        return p;
      }),
    );
    onChange(lines.join('\n'));
  };
  const exec = (cmd: string, _ui?: boolean, value?: string): boolean => {
    seen.push(cmd);
    if (cmd === 'delete') lines.splice(0, lines.length, '');
    else if (cmd === 'insertText') lines.splice(0, lines.length, ...(value ?? '').split('\n'));
    else return false;
    render();
    return true;
  };
  Object.defineProperty(document, 'execCommand', { value: exec, configurable: true });
  editor.addEventListener('beforeinput', () => seen.push('beforeinput'));
  editor.addEventListener('paste', () => seen.push('paste'));
  return { lines, seen };
}

/**
 * A Lexical stand-in, as recorded: an `insertText` input event is taken
 * with its line breaks (one paragraph, `<br>` between lines); the browser's
 * own insertion loses the line breaks; a paste over 4,000 bytes becomes a
 * file card and leaves the editor empty.
 */
export function lexical(editor: HTMLElement, onChange: (text: string) => void): { text: () => string; seen: string[] } {
  let text = '';
  const seen: string[] = [];
  const render = (): void => {
    const p = document.createElement('p');
    if (text === '') p.append(document.createElement('br'));
    text.split('\n').forEach((line, i) => {
      if (i > 0) p.append(document.createElement('br'));
      if (line !== '') p.append(Object.assign(document.createElement('span'), { textContent: line }));
    });
    editor.replaceChildren(p);
    onChange(text);
  };
  editor.addEventListener('beforeinput', (e) => {
    seen.push(`beforeinput:${e.inputType}`);
    e.preventDefault();
    if (e.inputType === 'insertText') text = e.data ?? '';
    else if (e.inputType === 'deleteContentBackward') text = '';
    render();
  });
  editor.addEventListener('paste', (e) => {
    seen.push('paste');
    e.preventDefault();
    const pasted = e.clipboardData?.getData('text/plain') ?? '';
    if (new TextEncoder().encode(pasted).length > 4000) return;
    text = pasted;
    render();
  });
  const exec = (cmd: string, _ui?: boolean, value?: string): boolean => {
    seen.push(cmd);
    if (cmd === 'insertText') text = (value ?? '').replace(/\n/g, '');
    else if (cmd === 'delete') text = '';
    else return false;
    render();
    return true;
  };
  Object.defineProperty(document, 'execCommand', { value: exec, configurable: true });
  return { text: () => text, seen };
}
