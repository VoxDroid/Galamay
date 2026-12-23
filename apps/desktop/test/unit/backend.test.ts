// The window's calls to the app (backend.ts) against what the app declares:
// each one names a command the app has and the window is allowed to call,
// with that command's own argument names, so nothing is refused or dropped on
// the way. A failure always comes back as something that can be shown.
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AppFailure, tauriBackend, type Backend } from '../../src/lib/backend.ts';

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>(),
  channels: [] as { onmessage: (e: unknown) => void }[],
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: tauri.invoke,
  Channel: class {
    onmessage: (e: unknown) => void = () => undefined;
    constructor() {
      tauri.channels.push(this);
    }
  },
}));

const APP = path.resolve(import.meta.dirname, '..', '..', 'src-tauri');
const read = (file: string): string => readFileSync(path.join(APP, file), 'utf8');

/**
 * Every command the app declares, with the argument names the window has to
 * send: as written where the command says `snake_case`, and in Tauri's own
 * camel case where it says nothing.
 */
function declared(): Map<string, string[]> {
  const out = new Map<string, string[]>();
  const command = /#\[tauri::command(\(rename_all = "snake_case"\))?\]\s*(?:#\[[^\]]*\]\s*)*pub (?:async )?fn (\w+)(?:<\w+: Runtime>)?\(([^{]*?)\)\s*(?:->|\{)/gs;
  const camel = (n: string): string => n.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());
  const sources = readdirSync(path.join(APP, 'src')).filter((f) => f.endsWith('.rs'));
  for (const m of sources.flatMap((f) => [...read(`src/${f}`).matchAll(command)])) {
    // Commas inside <...> belong to a type, so lifetimes and generics are taken out first.
    let list = m[3] ?? '';
    for (let was = ''; was !== list; ) {
      was = list;
      list = list.replace(/<[^<>]*>/g, '_');
    }
    const params = list
      .split(',')
      .map((p) => p.trim())
      .filter((p) => p !== '')
      .map((p) => ({ name: p.slice(0, p.indexOf(':')).trim(), type: p.slice(p.indexOf(':') + 1).trim() }))
      // What the app fills in itself: its own handles and state.
      .filter((p) => !/^(AppHandle|Core_|State_|tauri::WebviewWindow)/.test(p.type));
    out.set(
      m[2] ?? '',
      params.map((p) => (m[1] === undefined ? camel(p.name) : p.name)),
    );
  }
  return out;
}

const COMMANDS = declared();
const GRANTED = new Set((JSON.parse(read('capabilities/main.json')) as { permissions: string[] }).permissions);

/** A value that can be told from every other one. */
const v = (n: number): never => `value-${String(n)}` as never;

/** Calls each command of the backend with values of its own, apart from `subscribe`. */
async function callEach(name: keyof Backend): Promise<{ cmd: string; args: Record<string, unknown>; passed: unknown[] }> {
  const f = (tauriBackend as unknown as Record<keyof Backend, (...a: never[]) => Promise<unknown>>)[name].bind(tauriBackend);
  const passed = Array.from({ length: f.length }, (_, i) => v(i));
  tauri.invoke.mockClear();
  await f(...passed);
  expect(tauri.invoke).toHaveBeenCalledTimes(1);
  const [cmd, args] = tauri.invoke.mock.calls[0] as [string, Record<string, unknown> | undefined];
  return { cmd, args: args ?? {}, passed };
}

const snake = (name: string): string => name.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);
const names = (Object.keys(tauriBackend) as (keyof Backend)[]).filter((n) => n !== 'subscribe');

describe('the calls to the app', () => {
  beforeEach(() => {
    tauri.invoke.mockReset();
    tauri.invoke.mockResolvedValue('answer');
  });

  it('reads the app\'s own list of commands', () => {
    expect(COMMANDS.size).toBeGreaterThan(100);
    expect(COMMANDS.get('add_folder')).toEqual(['path', 'access']);
    expect(names.length).toBeGreaterThan(100);
  });

  it.each(names)('%s: a command the app has, allowed to the window, with its own arguments', async (name) => {
    const { cmd, args, passed } = await callEach(name);
    // The command is the method's own name, so a call never does something else.
    const own: Partial<Record<keyof Backend, string>> = { quitApp: 'quit_app' };
    expect(cmd).toBe(own[name] ?? snake(name));
    const params = COMMANDS.get(cmd);
    expect(params, `${cmd} is not a command of the app`).toBeDefined();
    expect(GRANTED.has(`allow-${cmd.replaceAll('_', '-')}`), `${cmd} is not allowed to the window`).toBe(true);
    expect(Object.keys(args).sort()).toEqual([...(params ?? [])].sort());
    // Every value arrives, each under one name, none swapped for another.
    expect((params ?? []).map((p) => args[p])).toEqual(passed);
  });

  it('gives back what the app answered', async () => {
    await expect(tauriBackend.pickFolder()).resolves.toBe('answer');
  });

  it('asks before quitting unless the user already confirmed', async () => {
    await tauriBackend.quitApp();
    expect(tauri.invoke).toHaveBeenLastCalledWith('quit_app', { confirmed: false });
    await tauriBackend.quitApp(true);
    expect(tauri.invoke).toHaveBeenLastCalledWith('quit_app', { confirmed: true });
  });

  it('hands every event of the app to the window', async () => {
    const seen: unknown[] = [];
    await tauriBackend.subscribe((e) => seen.push(e));
    const channel = tauri.channels.at(-1);
    expect(tauri.invoke).toHaveBeenCalledWith('subscribe', { on_event: channel });
    expect(COMMANDS.get('subscribe')).toEqual(['on_event']);
    expect(GRANTED.has('allow-subscribe')).toBe(true);
    channel?.onmessage({ kind: 'resync' });
    expect(seen).toEqual([{ kind: 'resync' }]);
  });

  it('turns every failure into one that can be shown', async () => {
    tauri.invoke.mockRejectedValueOnce({ code: 'refused', message: 'Not here.' });
    const refused = await tauriBackend.status().catch((e: unknown) => e);
    expect(refused).toBeInstanceOf(AppFailure);
    expect(refused).toMatchObject({ code: 'refused', message: 'Not here.' });
    // Anything else says nothing of the inside of the app.
    for (const odd of ['a string', null, { code: 'refused' }, { message: 'x' }, new Error('secret stack')]) {
      tauri.invoke.mockRejectedValueOnce(odd);
      const e = (await tauriBackend.status().catch((x: unknown) => x)) as AppFailure;
      expect(e.code).toBe('failed');
      expect(e.message).toContain('Something went wrong inside Galamay.');
    }
    // A failure passed on is not wrapped a second time.
    const own = new AppFailure('busy', 'One moment.');
    expect(AppFailure.from(own)).toBe(own);
  });
});
