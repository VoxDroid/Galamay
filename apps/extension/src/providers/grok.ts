/**
 * Grok (https://grok.com), from the page as recorded on 2026-12-09 (three
 * rounds; the third wins where they differ). What no recording showed is
 * marked "unconfirmed" here and in docs/providers.md.
 *
 * - Chat pages are `/` (a new chat) and `/c/<uuid>`. After a send the address
 *   gains `?rid=<reply id>`, which is never part of the chat id. Project
 *   chats were seen only as sidebar buttons without an address, so their
 *   address is unknown and they are left off.
 * - A new chat has no transcript and no `main` element until the first
 *   message.
 * - The composer is the Tiptap editor in `form[data-composer]`. The
 *   browser's text insertion and a paste both take 12,000 characters as
 *   text; an `insertText` input event does nothing. Enter sends.
 * - Each message is a row `div#response-<uuid>`; the user's row has
 *   `data-user-message-row`, and its exact text is `[data-bubble-text]`.
 * - The footer actions appear when Stop goes, while the text still grows for
 *   up to 0.4 s, so the reply ends after the footer is there, Stop is gone,
 *   and the text has been quiet for 1 s.
 * - A code card keeps its language only as a display label ("Galamay",
 *   "JSON", "Text" for none); lower case it is the tag. Single line breaks
 *   in paragraphs are `<br>`.
 * - The usage limit notice takes the place of a reply: reported as the
 *   message limit, never clicked.
 * - Signed-out and bot-check pages were not recorded (unconfirmed).
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';

export const grokProvider: ProviderSpec = {
  id: 'grok',
  name: 'Grok',
  matches: ['https://grok.com/*'],
  origins: ['https://grok.com'],
  paths: '^/(?:c/[^/]+/?)?$',
  chatIdPattern: `^/c/(${UUID})(?:[/?#]|$)`,
  composer: {
    selector: 'form[data-composer] div[data-query-bar-editor][contenteditable="true"]',
    kind: 'contenteditable',
    // A paste longer than the recorded 12,000 characters was not tried.
    insert: [{ via: 'execCommand' }, { via: 'paste', maxChars: 12_000 }],
  },
  // Generic: the recording shows the attach button (data-testid="attach-button") but no file input and no taken file.
  attach: 'generic',
  sendButton: 'form[data-composer] button[data-testid="chat-submit"]',
  stopButton: 'button[data-testid="composer-stop"]',
  messageList: '[data-testid="chat-transcript-scroller"]',
  userMessage: 'div[data-user-message-row]',
  assistantMessage: 'div[id^="response-"]:not([data-user-message-row])',
  messageId: 'id',
  userText: { selector: '[data-bubble-text]' },
  // One text with real line breaks (recorded): no line elements, so a first message is hidden whole and Galamay shows the user's words after the chip.
  // The request: the whole code card with its label and copy button (recorded).
  fold: { body: '[data-bubble-text]', request: '[data-markdown-code]' },
  assistantContent: '[data-response-markdown]',
  replyDone: '[data-testid="response-footer-actions"]',
  settleAfterDone: true,
  replyIgnore: '[data-no-copy], [data-pdf-exclude], button',
  codeBlock: {
    block: '[data-markdown-code]',
    code: 'pre > code',
    language: [{ text: 'bdi', strip: '^Text$' }],
  },
  newChatButton: 'button[aria-label^="New chat"]',
  states: {
    messageCap: '[data-testid="usage-limit-notice"]',
  },
  extract: 'markdown',
  settleMs: 1000,
  stallMs: 90_000,
};
