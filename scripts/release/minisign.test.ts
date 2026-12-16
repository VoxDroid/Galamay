import assert from 'node:assert/strict';
import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { test } from 'node:test';
import { check } from './minisign.ts';

const wrap = (...l: string[]): string => Buffer.from(`${l.join('\n')}\n`).toString('base64');

/** A key pair and a signer that write what Tauri's signer writes. */
function signer(id: string): { key: string; sign: (data: Buffer, comment: string) => string } {
  const pair = generateKeyPairSync('ed25519');
  const raw = pair.publicKey.export({ format: 'der', type: 'spki' }).subarray(-32);
  const keyId = Buffer.from(id.padEnd(8));
  return {
    key: wrap('untrusted comment: key', Buffer.concat([Buffer.from('Ed'), keyId, raw]).toString('base64')),
    sign: (data, comment) => {
      const s = sign(null, createHash('blake2b512').update(data).digest(), pair.privateKey);
      const g = sign(null, Buffer.concat([s, Buffer.from(comment)]), pair.privateKey);
      return wrap('untrusted comment: sig', Buffer.concat([Buffer.from('ED'), keyId, s]).toString('base64'), `trusted comment: ${comment}`, g.toString('base64'));
    },
  };
}

const file = Buffer.from('an installer');
const ours = signer('ours');
const good = ours.sign(file, 'timestamp:1\tfile:a.exe\tversion:1.2.3');

test('a signature for this file, key and version passes', () => {
  check(ours.key, good, file, '1.2.3');
});

test('another file, key, version or comment does not', () => {
  assert.throws(() => check(ours.key, good, Buffer.from('an installer!'), '1.2.3'), /does not fit the file/);
  assert.throws(() => check(ours.key, good, file, '1.2.4'), /not version:1\.2\.4/);
  assert.throws(() => check(ours.key, ours.sign(file, 'timestamp:1\tfile:a.exe'), file, '1.2.3'), /no version/);
  assert.throws(() => check(signer('theirs').key, good, file, '1.2.3'), /another key/);
  assert.throws(() => check(signer('ours').key, good, file, '1.2.3'), /does not fit the file/);
  const text = Buffer.from(good, 'base64').toString().replace('version:1.2.3', 'version:9.9.9');
  assert.throws(() => check(ours.key, Buffer.from(text).toString('base64'), file, '9.9.9'), /does not fit its comment/);
  assert.throws(() => check('', good, file, '1.2.3'), /not a minisign key/);
});
