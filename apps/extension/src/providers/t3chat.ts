/**
 * T3 Chat (https://t3.chat), from the page as recorded on 2026-12-09 (a
 * free account, one new chat, four messages, and a third look at the
 * new-chat page). What no recording showed is marked "unconfirmed" here and
 * in docs/providers.md.
 *
 * - Chat pages are `/` (a new chat) and `/chat/<uuid>`; the page makes the
 *   id itself and puts it in the address about 40 ms after the send.
 * - The composer is a textarea. A paste of a long text becomes an
 *   attachment, so text goes in by setting the value only. Enter sends.
 * - Send is the form's submit button, labelled "Send message" when there is
 *   text; while a reply is written a "Cancel message" button takes its
 *   place (it reads "Loading conversation..." for the first 250 ms or so of
 *   a new chat).
 * - The log (`div[role="log"]`) is there before the first message, with a
 *   welcome block in it: only rows with `data-message-id` are messages.
 *   2026-12-15: seen in a saved page, the log sits one level deeper (inside
 *   a div of `#chat-scroll-container`), so it is found as a descendant.
 *   A reply's row comes only with its first words, about 4 s after the send.
 * - The rows hold hidden headings ("Your message", "Assistant reply"); only
 *   the article of a reply is read, hidden text and buttons left out.
 * - A reply has no finished marker of its own: it ends once Cancel is gone
 *   and the text has not changed for 0.3 s.
 * - Code is drawn by Shiki, one line element per line plus an empty last
 *   one, so its text ends with one line break, which is removed. The tag is
 *   the label's `data-language-id`; a block without one reads "text".
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';
const FORM = '#chat-input-form';
const ROW = '[data-message-id]';
const USER = '[role="article"][aria-label="Your message"]';
const REPLY = '[role="article"][aria-label="Assistant message"]';
const CODE = 'div:has(> div > span[data-language-id]):has(> div.shiki > pre)';
const PILL = '[class~="group/attachment-pill"]';

export const t3ChatProvider: ProviderSpec = {
  id: 't3chat',
  name: 'T3 Chat',
  matches: ['https://t3.chat/*'],
  origins: ['https://t3.chat'],
  paths: '^/(?:chat/[^/]+/?)?$',
  chatIdPattern: `^/chat/(${UUID})(?:[/?#]|$)`,
  composer: {
    selector: `${FORM} textarea#chat-input`,
    kind: 'textarea',
    insert: [{ via: 'value' }],
    attachment: PILL,
    attachmentRemove: `${PILL} button[aria-label="Remove attachment"]`,
  },
  // Generic: the site's own page says attaching files is for subscribers; the chain tries and reports the site's refusal.
  attach: 'generic',
  sendButton: `${FORM} [aria-label="Message actions"] button[type="submit"][aria-label="Send message"]`,
  stopButton: `${FORM} button[aria-label="Cancel message"]`,
  messageList: '#chat-scroll-container div[role="log"]',
  userMessage: `${ROW}:has(> ${USER})`,
  assistantMessage: `${ROW}:has(${REPLY})`,
  messageId: 'data-message-id',
  // One paragraph with <br> and no line break characters: read as an editor's text.
  userText: { selector: `${USER} > form > .prose`, breaks: true },
  // No line elements are used, so a first message is hidden whole and Galamay shows the user's words after the chip.
  fold: { body: `${USER} > form > .prose`, request: CODE },
  assistantContent: REPLY,
  replyIgnore: 'button, .sr-only',
  codeBlock: {
    block: CODE,
    code: 'pre.shiki > code',
    language: [{ attr: 'data-language-id', selector: 'span[data-language-id]', strip: '^text$' }],
    trimTrailingNewline: true,
  },
  states: {},
  extract: 'markdown',
  settleMs: 300,
  stallMs: 90_000,
};
