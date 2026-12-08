import { access } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { startMockChat } from '../mock-chat/server.ts';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

export default async function globalSetup(): Promise<() => Promise<void>> {
  try {
    await access(path.join(ROOT, 'dist', 'development', 'manifest.json'));
  } catch {
    throw new Error('dist/development is missing: run "pnpm e2e" (it builds first) or "pnpm build:dev".');
  }
  const mock = await startMockChat();
  return async () => {
    await mock.close();
  };
}
