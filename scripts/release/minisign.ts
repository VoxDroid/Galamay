// Checks an update's signature the way the app does (tauri-plugin-updater):
// the project's key, the exact bytes, and the version it was signed for.
import { createHash, createPublicKey, verify } from 'node:crypto';

const ED25519_SPKI = Buffer.from('302a300506032b6570032100', 'hex');

/** The text inside a key or signature as Tauri writes it: base64 around minisign's own lines. */
const lines = (wrapped: string): string[] => Buffer.from(wrapped.trim(), 'base64').toString('utf8').split(/\r?\n/);

/**
 * Throws unless `signature` was made with the private half of `publicKey`,
 * over exactly `data`, for exactly `version`.
 */
export function check(publicKey: string, signature: string, data: Buffer, version: string): void {
  const key = Buffer.from(lines(publicKey)[1] ?? '', 'base64');
  if (key.length !== 42 || key.subarray(0, 2).toString() !== 'Ed') throw new Error('The public key is not a minisign key.');
  const [, sigLine = '', comment = '', globalLine = ''] = lines(signature);
  const sig = Buffer.from(sigLine, 'base64');
  const global = Buffer.from(globalLine, 'base64');
  if (sig.length !== 74 || global.length !== 64 || !comment.startsWith('trusted comment: ')) throw new Error('The signature is not a minisign signature.');
  // "ED": the signature covers the BLAKE2b hash of the file.
  if (sig.subarray(0, 2).toString() !== 'ED') throw new Error('The signature is of an old kind.');
  if (!sig.subarray(2, 10).equals(key.subarray(2, 10))) throw new Error('The signature was made with another key than the one in tauri.release.json.');

  const publicHalf = createPublicKey({ key: Buffer.concat([ED25519_SPKI, key.subarray(10)]), format: 'der', type: 'spki' });
  if (!verify(null, createHash('blake2b512').update(data).digest(), publicHalf, sig.subarray(10))) throw new Error('The signature does not fit the file.');
  const trusted = comment.slice('trusted comment: '.length);
  if (!verify(null, Buffer.concat([sig.subarray(10), Buffer.from(trusted)]), publicHalf, global)) throw new Error('The signature does not fit its comment.');
  const signed = trusted.split('\t').find((p) => p.startsWith('version:'));
  if (signed !== `version:${version}`) throw new Error(`The signature is for ${signed ?? 'no version'}, not version:${version}.`);
}
