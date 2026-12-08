/**
 * Finds processes by command line, for hard kills and for the check that a
 * run left nothing behind.
 */
import { execFileSync } from 'node:child_process';

export interface Proc {
  pid: number;
  name: string;
  cmd: string;
}

export function processes(): Proc[] {
  if (process.platform === 'win32') {
    const script =
      "Get-CimInstance Win32_Process | Select-Object ProcessId,Name,CommandLine | ConvertTo-Json -Compress";
    const out = execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], {
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
      windowsHide: true,
    });
    const list = JSON.parse(out) as Array<{ ProcessId: number; Name: string; CommandLine: string | null }>;
    return list.map((p) => ({ pid: p.ProcessId, name: p.Name ?? '', cmd: p.CommandLine ?? '' }));
  }
  const out = execFileSync('ps', ['-eo', 'pid=,comm=,args='], { encoding: 'utf8' });
  return out
    .split('\n')
    .filter(Boolean)
    .map((l) => {
      const m = /^\s*(\d+)\s+(\S+)\s+(.*)$/.exec(l);
      return { pid: Number(m?.[1]), name: m?.[2] ?? '', cmd: m?.[3] ?? '' };
    });
}

/** Chromium processes that use `profileDir`. */
export function browserPids(profileDir: string): number[] {
  const needle = profileDir.toLowerCase();
  return processes()
    .filter((p) => p.cmd.toLowerCase().includes(needle))
    .map((p) => p.pid);
}
