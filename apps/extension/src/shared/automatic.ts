/**
 * The messages the app sends by itself (docs/protocol.md section 12): a
 * scheduled message, and word that a background process ended. Each starts
 * with one of these lines. Seen in the chat, it is never the user's own act:
 * it closes no request for approval, ends no hold and stops no send again.
 */
import { INSTRUCTIONS_END, INSTRUCTIONS_START } from './internal.ts';

export const AUTOMATIC_LINES = [
  'Galamay sent this message at a time the user set. The user may be away.',
  'Galamay sent this scheduled message now because the user asked for it.',
  'Galamay sent this by itself because a background process ended. The user may be away.',
] as const;

/** Whether `text`, a message of the chat, is one the app sent by itself; the instruction block may stand in front of it. */
export function isAutomatic(text: string): boolean {
  let rest = text.trimStart();
  if (rest.startsWith(INSTRUCTIONS_START)) {
    const end = rest.indexOf(INSTRUCTIONS_END);
    if (end >= 0) rest = rest.slice(end + INSTRUCTIONS_END.length);
  }
  const words = rest.trim().split(/\s+/).join(' ');
  return AUTOMATIC_LINES.some((line) => words.startsWith(line));
}
