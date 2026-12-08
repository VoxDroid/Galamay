import { request } from 'node:http';

/** Sends a raw WebSocket upgrade and returns the HTTP status line's code. */
export function upgrade(port: number, headers: Record<string, string>, pathName = '/link', host = `127.0.0.1:${port}`, address = '127.0.0.1'): Promise<number> {
  return new Promise((resolve, reject) => {
    const req = request({
      host: address,
      port,
      path: pathName,
      headers: {
        Host: host,
        Connection: 'Upgrade',
        Upgrade: 'websocket',
        'Sec-WebSocket-Version': '13',
        'Sec-WebSocket-Key': Buffer.from('0123456789abcdef').toString('base64'),
        ...headers,
      },
      timeout: 5000,
    });
    req.on('upgrade', (res, socket) => {
      socket.destroy();
      resolve(res.statusCode ?? 0);
    });
    req.on('response', (res) => {
      res.resume();
      resolve(res.statusCode ?? 0);
    });
    req.on('timeout', () => req.destroy(new Error('timeout')));
    req.on('error', reject);
    req.end();
  });
}

