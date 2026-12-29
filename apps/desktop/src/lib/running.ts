// What the Running page says of a program in one line: the command in few
// words, the folder's name, how it ended and where it can be opened.
import { oneLine } from './text.ts';
import type { ProcessInfo } from './types.ts';

/** Programs whose line is what was typed, not the program and its switches. */
const SHELLS: ReadonlySet<string> = new Set(['bash', 'cmd', 'dash', 'fish', 'ksh', 'powershell', 'pwsh', 'sh', 'zsh']);
/** The switch after which a shell takes the line. */
const LINE_SWITCHES: ReadonlySet<string> = new Set(['-c', '-command', '/c']);

/** The last name of a path, with either separator; the whole of it when there is none. */
export function folderName(path: string): string {
  const names = path.split(/[\\/]/u).filter((n) => n !== '');
  return names[names.length - 1] ?? path;
}

/** The command in few words. */
export function shortCommand(p: ProcessInfo): string {
  if (p.short) return oneLine(p.short);
  // A program of an earlier run is known by its line only.
  if (p.program === '') return oneLine(p.line);
  const name = folderName(p.program).replace(/\.(?:bat|cmd|com|exe)$/iu, '');
  if (SHELLS.has(name.toLowerCase())) {
    const at = p.args.findIndex((a) => LINE_SWITCHES.has(a.toLowerCase()));
    const typed = at < 0 ? undefined : p.args[at + 1];
    if (typed !== undefined) return oneLine(typed);
  }
  return oneLine([name, ...p.args].join(' '));
}

/**
 * How a program that no longer runs ended. It failed only when it ended by
 * itself and not well, or could not start; one that was stopped did not fail,
 * and nothing is known of one from an earlier run.
 */
export function endedAs(p: ProcessInfo): 'ok' | 'failed' | 'stopped' {
  if (p.earlier) return 'stopped';
  if (p.ended) return p.ended;
  if (p.exit_code !== null) return p.exit_code === 0 ? 'ok' : 'failed';
  // Without an exit code and with nobody stopping it, the system ended it.
  return p.state === 'ended' || p.state.startsWith('could not start') || p.state.startsWith('stopped: too much output') ? 'failed' : 'stopped';
}

/** The ports it listens on, each once. */
export function portNumbers(p: ProcessInfo): number[] {
  return [...new Set((p.ports ?? []).map((x) => x.port))];
}
