/**
 * The name of the chosen model as a chat page shows it. It is page text:
 * kept to one line, without control or direction characters, and capped to
 * what the wire takes. Shown as text only.
 */
import { CHAT_MODEL_CHARS } from './protocol.ts';

/** Control characters and the characters that change the direction of text. */
// eslint-disable-next-line no-control-regex
const UNSHOWN = /[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g;

export function cleanModelName(raw: string): string {
  const line = raw.replace(/\s+/g, ' ').replace(UNSHOWN, '').trim();
  return Array.from(line).slice(0, CHAT_MODEL_CHARS).join('').trim();
}
