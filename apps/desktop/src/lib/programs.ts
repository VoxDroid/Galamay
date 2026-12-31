// The AI's programs in few words.
import type { ProcessInfo } from './types.ts';

const SHELLS = /^(?:pwsh|powershell|cmd|bash|sh|zsh|dash)$/i;

/** What a program is called in a line: its file's name and what it was given; for a line of a shell, the line. */
export function programWords(p: Pick<ProcessInfo, 'program' | 'args'>): string {
  const name = p.program.replace(/^.*[\\/]/, '').replace(/\.(?:exe|cmd|bat|com)$/i, '');
  const line = SHELLS.test(name) ? p.args.at(-1) : undefined;
  return line ?? [name, ...p.args].join(' ');
}
