/**
 * The user's saved prompts (docs/protocol.md section 6, "Prompt library"):
 * they are kept and changed in the Galamay app, which sends them with its
 * `settings`. Here a prompt is put into the message box from the side panel,
 * or takes the place of `/name` at the start of a message the user sends.
 */
import { PROMPT_NAME_CHARS, type SavedPrompt } from './protocol.ts';

const CALLED = new RegExp(`^\\s*/([a-z0-9_-]{1,${String(PROMPT_NAME_CHARS)}})(?:\\s+([\\s\\S]*))?$`, 'i');
const INPUT = '{input}';

/** The prompt's text with what the user wrote: where `{input}` stands, or behind the text. */
export function fillPrompt(prompt: SavedPrompt, input: string): string {
  const said = input.trim();
  if (prompt.text.includes(INPUT)) return prompt.text.split(INPUT).join(said).trim();
  return said === '' ? prompt.text.trim() : `${prompt.text.trim()}\n\n${said}`;
}

/**
 * What goes out for the user's message: the prompt when it starts with the
 * `/name` of one of theirs, else the message as it is (a command of the
 * site's own stays the site's).
 */
export function expandPrompt(message: string, prompts: readonly SavedPrompt[]): string {
  // The pattern takes the whole message or nothing.
  return message.replace(CALLED, (whole, name: string, said: string | undefined) => {
    const prompt = prompts.find((p) => p.name === name.toLowerCase());
    return prompt === undefined ? whole : fillPrompt(prompt, said ?? '');
  });
}

/** One line saying what a prompt asks, for a list. */
export function promptLine(text: string): string {
  const line = text.split(INPUT).join('').trim().replace(/\n.*$/s, '').trim();
  const chars = Array.from(line);
  return chars.length > 120 ? `${chars.slice(0, 119).join('').trimEnd()}…` : line;
}
