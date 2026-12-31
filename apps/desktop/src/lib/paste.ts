// What people paste to add a tool server: a command line, an address, or the
// JSON block a README gives. The text may come from anywhere, so nothing is
// run or saved here: the page shows all of what was read and asks first.
import { tr } from '../generated/i18n/tr.ts';

export interface PastedProgram {
  kind: 'program';
  command: string;
  args: string[];
  env: Record<string, string>;
  cwd: string | null;
}

export interface PastedAddress {
  kind: 'address';
  url: string;
  headers: Record<string, string>;
}

export interface Pasted {
  /** The name it was given, or one made from what it runs or reaches. */
  name: string;
  how: PastedProgram | PastedAddress;
  /** Fields of the block that Galamay does not use. */
  unused: string[];
}

/** A value the block left for the person to fill in, for one server only. */
export interface Blank {
  /** Which server, and the text that stands for it or the entry left empty. */
  key: string;
  /** What to call it. */
  label: string;
  secret: boolean;
  /** An entry left empty may stay so. */
  optional: boolean;
  /** The server it is for, as the block names it. */
  server: string;
  /** Where it goes: the host it is sent to, or the command line it is given to. */
  to: { kind: 'address'; host: string } | { kind: 'program'; line: string };
}

export type Read = { servers: Pasted[]; inputs: Record<string, { label: string; secret: boolean }> } | { error: string };

/** The most text that is read. */
export const MAX_PASTE = 100_000;

const SECRET = /token|key|secret|passw|credential|\bpat\b|authorization|x{6}/iu;

/** Names whose values are not shown before they are asked for. */
const HIDDEN = new RegExp(`${SECRET.source}|cookie|auth`, 'iu');

/** Whether an entry's or header's value is a secret: by its name, or because it holds one that was typed as such. */
export const secretEntry = (name: string, value: string, typed: readonly string[]): boolean => HIDDEN.test(name) || typed.some((t) => value.includes(t));

const isAuth = (name: string): boolean => name.toLowerCase() === 'authorization';

/** The Authorization header, however its name is written. */
export const authOf = (headers: Record<string, string>): string | undefined => Object.entries(headers).find(([name]) => isAuth(name))?.[1];

/** The headers with `value` as their one Authorization, under that spelling, or with none. */
export function withAuth(headers: Record<string, string>, value: string | undefined): Record<string, string> {
  const all = Object.entries(headers);
  const at = all.findIndex(([name]) => isAuth(name));
  const out = all.filter(([name]) => !isAuth(name));
  if (value !== undefined) out.splice(at < 0 ? out.length : at, 0, ['Authorization', value]);
  return Object.fromEntries(out);
}

const record = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** JSON as editors write it: without its comments and the commas before a closing bracket. */
export function plainJson(text: string): string {
  let out = '';
  for (let i = 0; i < text.length; i += 1) {
    const c = text.charAt(i);
    if (c === '"') {
      let end = i + 1;
      while (end < text.length && text.charAt(end) !== '"') end += text.charAt(end) === '\\' ? 2 : 1;
      out += text.slice(i, end + 1);
      i = end;
    } else if (c === '/' && text.charAt(i + 1) === '/') {
      while (i + 1 < text.length && text.charAt(i + 1) !== '\n') i += 1;
    } else if (c === '/' && text.charAt(i + 1) === '*') {
      const end = text.indexOf('*/', i + 2);
      i = end < 0 ? text.length : end + 1;
    } else if (c === ',' && /^(?:\s|\/\/[^\n]*\n|\/\*[\s\S]*?\*\/)*[}\]]/u.test(text.slice(i + 1))) {
      // A comma with nothing after it.
    } else {
      out += c;
    }
  }
  return out;
}

/** The words of a command line. Quotes keep spaces; a backslash is a backslash, as Windows paths have them. */
export function words(line: string): string[] | null {
  const out: string[] = [];
  let word = '';
  let begun = false;
  let quote = '';
  for (let i = 0; i < line.length; i += 1) {
    const c = line.charAt(i);
    if (quote) {
      if (c === quote) quote = '';
      else if (quote === '"' && c === '\\' && line.charAt(i + 1) === '"') {
        word += '"';
        i += 1;
      } else word += c;
    } else if (c === '"' || c === "'") {
      quote = c;
      begun = true;
    } else if (/\s/u.test(c)) {
      if (begun) out.push(word);
      word = '';
      begun = false;
    } else {
      word += c;
      begun = true;
    }
  }
  if (quote) return null;
  if (begun) out.push(word);
  return out;
}

/** A name Galamay takes: 1 to 24 of a-z 0-9 _ -, starting with a letter, and not one in `taken`. */
export function makeName(from: string, taken: ReadonlySet<string>): string {
  const slug = from
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/gu, '-')
    .replace(/^[^a-z]+|-+$/gu, '')
    .slice(0, 24);
  const base = slug || 'server';
  let name = base;
  for (let n = 2; taken.has(name); n += 1) name = `${base.slice(0, 23 - String(n).length)}-${String(n)}`;
  return name;
}

const LAUNCHERS = new Set(['npx', 'uvx', 'bunx', 'pnpm', 'yarn', 'bun', 'deno', 'node', 'python', 'python3', 'uv', 'docker', 'cmd', 'dotnet', 'java']);
const PASSED = new Set(['run', 'tool', 'dlx', 'exec', '-y', '-i', '--rm', '/c', '--']);

export const lastPart = (path: string): string => path.replace(/^.*[\\/]/u, '');
const stem = (file: string): string => file.replace(/\.(?:exe|cmd|bat|com|js|cjs|mjs|py|jar|sh|dll)$/iu, '');

/** A short name for a program or an address that came without one. */
export function nameFrom(how: Pasted['how']): string {
  if (how.kind === 'address') {
    // What stands before an @ is a name to sign in with, not the host.
    const host = /^[a-z]+:\/\/(?:[^/?#]*@)?(\[[^\]]*\]|[^/?#:]+)/iu.exec(how.url)?.[1] ?? '';
    if (host === 'localhost' || /^[\d.]+$|^\[/u.test(host)) return 'local';
    const parts = host.split('.');
    return parts.slice(0, -1).find((p) => !['mcp', 'api', 'www'].includes(p)) ?? host;
  }
  const program = stem(lastPart(how.command)).toLowerCase();
  let of = program;
  if (LAUNCHERS.has(program)) {
    const given = how.args.find((a) => !a.startsWith('-') && !PASSED.has(a) && !LAUNCHERS.has(a));
    if (given !== undefined) {
      const bare = given.replace(/(?!^)@[^@/]*$/u, '');
      const scope = bare.startsWith('@') ? bare.slice(1).replace(/\/.*$/u, '') : '';
      const pack = lastPart(bare);
      of = pack === 'mcp' || pack === 'mcp-server' ? scope || pack : stem(pack);
    }
  }
  return of.replace(/^(?:mcp-server-|server-|mcp-)|(?:-mcp-server|-mcp)$/giu, '') || of;
}

const OTHER_PROGRAMS = /^(?:claude|codex|gemini)\s+mcp\s+add\b|^code\s+--add-mcp\b/u;

function commandLine(text: string): Read {
  const joined = text.replace(/(?<![ \t])[ \t]+[\\^`][ \t]*\r?\n/gu, ' ');
  const lines = joined.split(/\r?\n/u).map((l) => l.trim()).filter((l) => l !== '' && !l.startsWith('```') && !l.startsWith('#'));
  const [first, more] = lines;
  if (first === undefined) return { error: tr('There is nothing to read.') };
  if (more !== undefined) return { error: tr('Paste one command, one address or one config block.') };
  const line = first.replace(/^[$>]\s+/u, '');
  if (/^(?:https?|wss?):\/\/\S+$/iu.test(line)) {
    const how: PastedAddress = { kind: 'address', url: line, headers: {} };
    return { servers: [{ name: nameFrom(how), how, unused: [] }], inputs: {} };
  }
  if (OTHER_PROGRAMS.test(line)) return { error: tr('That line adds a server to another program. Paste the command or the config block instead.') };
  const all = words(line);
  if (all === null) return { error: tr('A quote in the command is not closed.') };
  const env: Record<string, string> = {};
  while (/^[A-Za-z_]\w*=/u.test(all[0] ?? '')) {
    const [entry] = all.splice(0, 1) as [string];
    const at = entry.indexOf('=');
    env[entry.slice(0, at)] = entry.slice(at + 1);
  }
  const [command, ...args] = all;
  if (command === undefined) return { error: tr('There is no command in that text.') };
  const how: PastedProgram = { kind: 'program', command, args, env, cwd: null };
  return { servers: [{ name: nameFrom(how), how, unused: [] }], inputs: {} };
}

/** Text entries of a block's object, or null when one is none. */
function entries(v: unknown): Record<string, string> | null {
  if (v === undefined || v === null) return {};
  if (!record(v)) return null;
  const out: Record<string, string> = {};
  for (const [k, x] of Object.entries(v)) {
    if (!['string', 'number', 'boolean'].includes(typeof x)) return null;
    out[k] = String(x);
  }
  return out;
}

/** The fields that are read, and those whose absence changes nothing. */
const USED = new Set(['command', 'args', 'env', 'cwd', 'url', 'serverUrl', 'headers', 'type', 'transport', 'name', 'description']);

function oneServer(name: string, v: unknown): Pasted | string {
  // A block of one server may give it no name.
  const said = name || 'server';
  const bad = (): string => tr('The block for {name} is not one Galamay can read.', { name: said });
  if (!record(v)) return bad();
  const url = v['url'] ?? v['serverUrl'];
  const command = v['command'];
  const unused = Object.keys(v).filter((k) => !USED.has(k));
  if (typeof command === 'string' && command.trim() !== '') {
    const args = v['args'] ?? [];
    const env = entries(v['env']);
    const cwd = v['cwd'] ?? null;
    if (!Array.isArray(args) || args.some((a) => !['string', 'number', 'boolean'].includes(typeof a)) || env === null || (cwd !== null && typeof cwd !== 'string') || url !== undefined) return bad();
    const how: PastedProgram = { kind: 'program', command: command.trim(), args: args.map(String), env, cwd };
    return { name: name || nameFrom(how), how, unused };
  }
  const headers = entries(v['headers']);
  if (typeof url !== 'string' || url.trim() === '' || headers === null) return tr('The block for {name} has no command and no address.', { name: said });
  const how: PastedAddress = { kind: 'address', url: url.trim(), headers };
  return { name: name || nameFrom(how), how, unused };
}

const isServer = (v: unknown): boolean => record(v) && ['command', 'url', 'serverUrl'].some((k) => typeof v[k] === 'string' && v[k] !== '');

/** What the `inputs` list of a block says about the values it asks for. */
function declared(v: unknown): Record<string, { label: string; secret: boolean }> {
  const out: Record<string, { label: string; secret: boolean }> = {};
  for (const i of Array.isArray(v) ? v : []) {
    if (!record(i) || typeof i['id'] !== 'string') continue;
    const id = i['id'];
    out[`\${input:${id}}`] = { label: typeof i['description'] === 'string' ? i['description'] : id, secret: i['password'] === true };
  }
  return out;
}

function block(text: string): Read {
  // A piece cut out of a larger file starts with a name: "name": { ... }
  const trimmed = text.trim().replace(/,$/u, '');
  // What starts with a bracket or a name is an object, when it is JSON at all.
  let root: Record<string, unknown>;
  try {
    root = JSON.parse(plainJson(trimmed.startsWith('"') ? `{${trimmed}}` : trimmed)) as Record<string, unknown>;
  } catch {
    return { error: tr('The config block is not complete or has a mistake in it. Copy all of it, from the first bracket to the last.') };
  }
  const mcp = root['mcp'];
  const inner = [root['mcpServers'], root['servers'], record(mcp) ? mcp['servers'] : undefined].find(record);
  const map = inner ?? (isServer(root) ? { '': root } : root);
  const listed = Object.entries(map);
  if (listed.length === 0 || !listed.some(([, v]) => isServer(v))) return { error: tr('The config block names no server.') };
  const servers: Pasted[] = [];
  for (const [name, v] of listed) {
    const one = oneServer(name, v);
    if (typeof one === 'string') return { error: one };
    servers.push(one);
  }
  return { servers, inputs: declared(root['inputs'] ?? (record(mcp) ? mcp['inputs'] : undefined)) };
}

/** Reads a pasted text, or says what is wrong with it. */
export function readPaste(text: string): Read {
  if (text.length > MAX_PASTE) return { error: tr('That is too much text for a tool server.') };
  const inside = text.trim().replace(/^```[a-z]*/iu, '');
  const start = (inside.endsWith('```') ? inside.slice(0, -3) : inside).trim();
  return /^[{"]/u.test(start) ? block(start) : commandLine(text);
}

/** Texts that stand for something of the person's own. */
const PLACEHOLDER = /<[^<>\r\n]{1,80}>|\$\{[^}\r\n]{1,80}\}|(?:[A-Za-z]:)?(?:[^\s"'=]{0,200}[\\/])?path[\\/]to[\\/][^\s"']*|[\w-]{0,200}x{6,}[\w-]*|\b(?:YOUR|your)[_-][\w-]*[A-Za-z0-9]/gu;

/** Every text of a server that may hold a placeholder, with the name of its entry. */
function texts(how: Pasted['how']): { entry: string; text: string }[] {
  const named = (r: Record<string, string>): { entry: string; text: string }[] => Object.entries(r).map(([entry, text]) => ({ entry, text }));
  if (how.kind === 'address') return [{ entry: '', text: how.url }, ...named(how.headers)];
  return [{ entry: '', text: how.command }, ...how.args.map((text) => ({ entry: '', text })), { entry: '', text: how.cwd ?? '' }, ...named(how.env)];
}

// Each server has its own keys: what is typed for one never reaches another.
const askedKey = (server: number, placeholder: string): string => `${String(server)}\n${placeholder}`;
const emptyKey = (server: number, entry: string): string => `${String(server)}\n\n${entry}`;

function goesTo(how: Pasted['how']): Blank['to'] {
  if (how.kind === 'program') return { kind: 'program', line: [how.command, ...how.args].join(' ') };
  return { kind: 'address', host: URL.canParse(how.url) ? new URL(how.url).host : how.url };
}

/** What has to be filled in before the servers can be saved. */
export function blanks(read: Extract<Read, { servers: Pasted[] }>): Blank[] {
  return read.servers.flatMap((s, i) => {
    const goes = { server: s.name, to: goesTo(s.how) };
    /** Each placeholder, with the entries it stands in. */
    const found = new Map<string, Set<string>>();
    const empty: Blank[] = [];
    for (const { entry, text } of texts(s.how)) {
      for (const [placeholder] of text.matchAll(PLACEHOLDER)) {
        const entries = found.get(placeholder) ?? new Set<string>();
        if (entry) entries.add(entry);
        found.set(placeholder, entries);
      }
      if (entry && text === '') empty.push({ key: emptyKey(i, entry), label: entry, secret: SECRET.test(entry), optional: true, ...goes });
    }
    const asked = [...found].map(([placeholder, entries]): Blank => {
      const said = read.inputs[placeholder];
      const label = said?.label ?? (entries.size > 0 ? `${[...entries].join(', ')}: ${placeholder}` : placeholder);
      const secret = said?.secret === true || [label, ...entries].some((x) => SECRET.test(x));
      return { key: askedKey(i, placeholder), label, secret, optional: false, ...goes };
    });
    return [...asked, ...empty];
  });
}

/** The servers with what was typed put in. */
export function fillIn(servers: Pasted[], answers: Record<string, string>): Pasted[] {
  return servers.map((s, i) => {
    const put = (text: string): string => text.replace(PLACEHOLDER, (placeholder) => answers[askedKey(i, placeholder)] ?? placeholder);
    const all = (r: Record<string, string>): Record<string, string> =>
      Object.fromEntries(Object.entries(r).map(([k, v]) => [k, v === '' ? (answers[emptyKey(i, k)] ?? '') : put(v)]));
    const how: Pasted['how'] =
      s.how.kind === 'address'
        ? { kind: 'address', url: put(s.how.url), headers: all(s.how.headers) }
        : { kind: 'program', command: put(s.how.command), args: s.how.args.map(put), env: all(s.how.env), cwd: s.how.cwd === null ? null : put(s.how.cwd) };
    return { ...s, how };
  });
}
