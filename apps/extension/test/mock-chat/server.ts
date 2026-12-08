/**
 * Serves the mock chat on http://127.0.0.1:47690 (the only origin the mock
 * provider matches). Any path that is not a static file gets the page, so
 * /c/<id> URLs work after a reload.
 *
 *   node test/mock-chat/server.ts      (manual use)
 */
import { createServer, type Server } from 'node:http';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { MOCK_CHAT_PORT } from '../../src/providers/mock.ts';

const DIR = path.dirname(fileURLToPath(import.meta.url));

const STATIC: Record<string, [string, string]> = {
  '/static/mock-chat.js': ['mock-chat.js', 'text/javascript; charset=utf-8'],
  '/static/mock-chat.css': ['mock-chat.css', 'text/css; charset=utf-8'],
};

export async function startMockChat(port = MOCK_CHAT_PORT): Promise<{ url: string; close: () => Promise<void> }> {
  const server: Server = createServer((req, res) => {
    const url = new URL(req.url ?? '/', `http://127.0.0.1:${port}`);
    const entry = STATIC[url.pathname];
    const [file, type] = entry ?? ['index.html', 'text/html; charset=utf-8'];
    if (url.pathname === '/favicon.ico') {
      res.writeHead(404).end();
      return;
    }
    readFile(path.join(DIR, file))
      .then((body) => {
        res.writeHead(200, { 'content-type': type, 'cache-control': 'no-store' });
        res.end(body);
      })
      .catch(() => {
        res.writeHead(500).end();
      });
  });
  await new Promise<void>((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', () => resolve());
  });
  return {
    url: `http://127.0.0.1:${port}/`,
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { url } = await startMockChat();
  console.log(`mock chat on ${url}`);
}
