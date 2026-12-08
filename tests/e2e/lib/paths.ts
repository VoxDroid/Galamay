import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const E2E_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const REPO_ROOT = path.resolve(E2E_ROOT, '..', '..');
export const OUT_DIR = path.join(E2E_ROOT, '.out');
export const EXTENSION_DIR = path.join(OUT_DIR, 'extension');
/** Every temporary folder of a run lives under this prefix in the system temp folder. */
export const TEMP_PREFIX = 'galamay-e2e-';
