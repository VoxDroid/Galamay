/**
 * Mistral Le Chat (https://chat.mistral.ai), from the page as recorded on
 * 2026-12-09 (a free account, one new chat, four messages, and a third look
 * at the new-chat page). The site was renamed and reworked shortly before
 * ("Vibe", with "Work" and "Code"): what no recording showed is marked
 * "unconfirmed" here and in docs/providers.md.
 *
 * - The chat now lives under `/work`: `/chat` redirects there, and a chat's
 *   address is `/work/<uuid>` about 0.7 s after the first send. Older
 *   `/chat/<uuid>` links were not opened and are left off.
 * - The composer is a ProseMirror editor inside `[data-composer-editor]`.
 *   Sent user messages are ProseMirror elements too (read-only), so the
 *   composer is always found through that wrapper. The browser's text
 *   insertion takes 12,000 characters as text; a paste of 1,000 characters
 *   or more becomes a pasted-text pill, so a paste is tried only up to the
 *   500 characters seen to stay text. Enter sends.
 * - The send button is the last submit button of the form (an empty one
 *   sits before the editor); it is disabled with an empty composer. While a
 *   reply is written, "Stop generation" takes its place.
 * - Each turn is `[data-message-author-role]` with `data-message-id`; a new
 *   reply's id starts with "assistant" for about a second, which is not its
 *   real id. A reply may start with a collapsed reasoning section; only the
 *   answer part (`[data-message-part-type="answer"]`) is read.
 * - A reply has no finished marker of its own: it ends when Stop is gone and
 *   the answer has not changed for 1 s. The last words can land just as Stop
 *   goes; the "Was this helpful?" strip that comes and goes after it is
 *   outside the answer.
 * - A code block keeps its tag in its header ("text" for none); the code is
 *   `pre > code`, one line element per line.
 * - The Knowledge opt-in banner above the composer is not a state and is
 *   never clicked. Signed-out, bot-check and limit pages were not seen.
 * - The message limit (2026-12-15): a notice above the composer, two `p` lines
 *   and an upgrade button, with no stable attribute. It is told by the first
 *   line's words, in a `p` outside every message. The saved page shows no stop
 *   control then, and the only submit button with an icon is disabled.
 * - 2026-12-25, read live: the first message of a chat is shown with markdown's
 *   escapes (`\[galamay instructions\]`), still one `p` per line; the later ones
 *   are not. Galamay reads its own text without them (src/content/fold.ts).
 * - Labels are in English where no other mark exists (Stop generation).
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';
const FORM = 'form:has([data-composer-editor])';

export const mistralProvider: ProviderSpec = {
  id: 'mistral',
  name: 'Mistral Le Chat',
  matches: ['https://chat.mistral.ai/*'],
  origins: ['https://chat.mistral.ai'],
  paths: `^/work(?:/${UUID})?/?$`,
  newChatUrl: 'https://chat.mistral.ai/work',
  chatIdPattern: `^/work/(${UUID})(?:[/?#]|$)`,
  // Unverified: the name these pages put after the conversation's title.
  titleNames: ['Le Chat', 'Mistral AI'],
  // 2026-12-15, seen live: a new chat's page name was told as its title.
  noTitle: ['Vibe Work'],
  composer: {
    selector: '[data-composer-editor] .ProseMirror[contenteditable="true"]',
    kind: 'contenteditable',
    insert: [{ via: 'execCommand' }, { via: 'paste', maxChars: 500 }],
    attachment: '[data-composer-editor] button.pasted-text-node',
  },
  // The empty submit button before the editor has no icon.
  // Generic: no recording shows an upload control or a taken file (only a pasted-text chip).
  attach: 'generic',
  // The model picker's label in the composer ("Fast" on the recorded pages).
  model: `${FORM} button[aria-label="Choose model"] > span`,
  sendButton: `${FORM} button[type="submit"]:has(svg)`,
  stopButton: `${FORM} button[aria-label="Stop generation"]`,
  messageList: 'main:has([data-message-author-role])',
  userMessage: 'div[data-message-author-role="user"]',
  assistantMessage: 'div[data-message-author-role="assistant"]',
  messageId: 'data-message-id',
  messageIdTemporary: '^assistant',
  // One p per line, as typed (a blank line is an empty p).
  userText: { selector: '.ProseMirror[contenteditable="false"]', lines: 'p' },
  fold: { body: '.ProseMirror[contenteditable="false"]', lines: 'p', request: '.markdown-fenced-code-root' },
  assistantContent: '[data-message-part-type="answer"]',
  // 2026-12-25, read live: a reply that thinks twice has an answer part after each thought, and the request may be in the second.
  assistantContentAll: true,
  replyIgnore: 'button, [role="img"], [data-message-part-type="reasoning"]',
  codeBlock: {
    block: '[data-testid="code-block"]',
    code: 'pre > code',
    language: [{ text: '.inline-flex > span', strip: '^text$' }],
  },
  // 2026-12-15: the limit notice above the composer has no stable attribute; it is told by its words (English only; unconfirmed in other languages).
  states: { messageCapText: { selector: 'p', pattern: '^you.ve used your messages for now' } },
  extract: 'markdown',
  settleMs: 1000,
  stallMs: 90_000,
};
