import path from 'node:path';
import { access } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
import { EXTENSION_DIR, REPO_ROOT } from './paths.ts';
import { GALAMAYD } from './galamayd.ts';

export default async function globalSetup(): Promise<() => Promise<void>> {
  for (const need of [path.join(EXTENSION_DIR, 'manifest.json'), GALAMAYD]) {
    try {
      await access(need);
    } catch {
      throw new Error(`${need} is missing: run "pnpm e2e" in tests/e2e, which builds it first.`);
    }
  }
  const server = path.join(REPO_ROOT, 'apps', 'extension', 'test', 'mock-chat', 'server.ts');
  const { startMockChat } = (await import(pathToFileURL(server).href)) as {
    startMockChat: (port?: number) => Promise<{ url: string; close: () => Promise<void> }>;
  };
  let mock;
  try {
    mock = await startMockChat();
  } catch (e) {
    throw new Error(`could not start the mock chat on 127.0.0.1:47690 (is another test run using it?): ${String(e)}`);
  }
  return async () => {
    await mock.close();
  };
}
