/**
 * OpenRouter's chat (https://openrouter.ai/chat), from the page as recorded
 * on 2026-12-09: the composer first, then (round 3) one room with a free
 * model and four messages, and the new-room page. What no recording showed
 * is marked "unconfirmed" here and in docs/providers.md.
 *
 * - The chat is `/chat`; a room is named in the query: on the first send
 *   the address becomes `/chat?room=orc-<digits>-<letters and digits>`.
 * - The composer is a textarea. A paste of a long text becomes a file
 *   attachment, so text goes in by setting the value only. Enter sends.
 * - Send and stop are one button (`data-testid="send-button"`) whose label
 *   reads "Send message" or "Stop".
 * - Turns carry test ids (`user-message`, `assistant-message`); the answer
 *   is `[data-message-bubble="assistant"]`. A reply is finished once its
 *   cost line is there and the button reads "Send message" again; the text
 *   still changes for 100 to 400 ms after that (the page types out text it
 *   has already received), so the reply must then be quiet for 0.6 s.
 * - A code block's text mostly ends with a line break (two of three
 *   recorded blocks), which is removed; the language is the header's text,
 *   and a block without a tag has no header.
 * - 2026-12-15, seen live: the site now gives a new room its id before any
 *   message is sent. Such a room has no message list; the block of model
 *   preset cards (`playground-model-presets`) stands in its place, so it is
 *   `emptyChat`: the missing list is no problem there.
 * - Signed-out pages, limits and the "Insufficient credits" dialog (in the
 *   page, never opened) are not mapped.
 */
import type { ProviderSpec } from './spec.ts';

const SEND = 'button[data-testid="send-button"]';

export const openRouterProvider: ProviderSpec = {
  id: 'openrouter',
  name: 'OpenRouter',
  matches: ['https://openrouter.ai/*'],
  origins: ['https://openrouter.ai'],
  paths: '^/chat/?$',
  newChatUrl: 'https://openrouter.ai/chat',
  chatIdPattern: '^/chat/?\\?(?:[^#]*&)?room=(orc-\\d+-[A-Za-z0-9]+)(?:[&#]|$)',
  // 2026-12-15, seen live: the page's own name was told as the title of a chat.
  noTitle: ['AI Chat Playground - Compare AI Models Side by Side'],
  composer: {
    selector: 'textarea[data-testid="composer-input"]',
    kind: 'textarea',
    insert: [{ via: 'value' }],
    attachment: 'button[aria-label^="Open attachment preview"]',
    attachmentRemove: 'button[aria-label="Remove attachment"]',
  },
  // Unverified: the recording shows "Attach uploaded file" and the attachment preview a pasted text
  // becomes; pasting a file was not recorded. A file that does not show up sends nothing.
  attach: {
    via: ['paste'],
    added: 'button[aria-label^="Open attachment preview"]',
    remove: 'button[aria-label="Remove attachment"]',
    verified: false,
  },
  sendButton: `${SEND}[aria-label="Send message"]`,
  stopButton: `${SEND}[aria-label="Stop"]`,
  messageList: '[data-testid="message-list-content"]',
  // 2026-12-15: a new room has its id (`room=orc-...`) before any message; it shows its preset cards in place of the list.
  emptyChat: '[data-testid="playground-model-presets"]',
  userMessage: '[data-testid="user-message"]',
  assistantMessage: '[data-testid="assistant-message"]',
  // The text keeps its line breaks: the page puts a line break character after each <br>.
  userText: { selector: '[data-message-bubble="user"] [data-message-collapse-region="true"]' },
  // One text: no line elements, so a first message is hidden whole and Galamay shows the user's words after the chip.
  fold: { body: '[data-message-bubble="user"] [data-message-collapse-region="true"]', request: '[class~="group/codeblock"]' },
  assistantContent: '[data-message-bubble="assistant"]',
  // 2026-12-15, seen live: the words and a code box are two bubbles of the one reply.
  assistantContentAll: true,
  replyDone: '[data-testid="generation-cost-line"]',
  settleAfterDone: true,
  replyIgnore: 'button',
  codeBlock: {
    block: '[class~="group/codeblock"]',
    code: 'pre > code',
    language: [{ text: ':scope > div:first-child' }],
    trimTrailingNewline: true,
  },
  observe: ['aria-label'],
  // 2026-12-15, seen live: a free model's provider refuses a message sent too soon and the site writes this in the reply's row, which then
  // never finishes (English only; unconfirmed in other languages).
  states: { messageCapText: { selector: 'div[data-dd-privacy="hidden"] span', pattern: 'rate limit exceeded', inRow: true, retry: { afterMs: 20_000, times: 3, whileShown: true } } },
  extract: 'markdown',
  // 2026-12-15, seen live: the words are drawn after the cost line shows, and a code box a moment after the words.
  settleMs: 1500,
  stallMs: 90_000,
};
