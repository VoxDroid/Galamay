/**
 * Where the tests keep their temporary folders (browser profiles, builds).
 * Paths can end up in screenshots and logs, so they must not contain the
 * user's name: on Windows the shared Public folder, which every user can
 * write to, as the desktop app's tests do. GALAMAY_E2E_ROOT overrides it.
 */
import { mkdirSync, mkdtempSync, rmdirSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

export const RUN_ROOT =
  process.env['GALAMAY_E2E_ROOT'] ??
  (process.platform === 'win32'
    ? path.join(process.env['PUBLIC'] ?? 'C:\\Users\\Public', 'galamay-extension-tests')
    : path.join(os.tmpdir(), 'galamay-extension-tests'));

function checkRunRoot(): void {
  const name = os.userInfo().username.toLowerCase();
  if (name.length > 0 && RUN_ROOT.toLowerCase().includes(name)) {
    throw new Error(
      `The test folders would be under ${RUN_ROOT}, which contains the user name. Set GALAMAY_E2E_ROOT to a folder without it.`,
    );
  }
}

/** A new empty folder under the run root, and a way to remove it (and the root once empty). */
export function tempDir(label: string): { dir: string; cleanup: () => void } {
  checkRunRoot();
  mkdirSync(RUN_ROOT, { recursive: true });
  const dir = mkdtempSync(path.join(RUN_ROOT, `${label}-`));
  return {
    dir,
    cleanup: () => {
      rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
      try {
        // Only when no other run still uses it.
        rmdirSync(RUN_ROOT);
      } catch {
        // not empty, or already gone
      }
    },
  };
}
