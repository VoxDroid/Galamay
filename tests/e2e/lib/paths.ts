import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const E2E_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const REPO_ROOT = path.resolve(E2E_ROOT, '..', '..');
export const OUT_DIR = path.join(E2E_ROOT, '.out');
export const EXTENSION_DIR = path.join(OUT_DIR, 'extension');
/** Every temporary folder of a test starts with this prefix. */
export const TEMP_PREFIX = 'galamay-e2e-';
/**
 * Where every test folder lives: a folder of its own under the shared public
 * folder (C:\Users\Public on Windows), so no path a test makes, logs or shows
 * carries the user's account name. Removed when a run ends empty.
 */
export const SUITE_ROOT = path.join(process.env['PUBLIC'] ?? os.tmpdir(), `${TEMP_PREFIX}suite`);
