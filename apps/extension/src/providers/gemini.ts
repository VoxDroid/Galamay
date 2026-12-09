/**
 * Gemini (https://gemini.google.com), from the page as recorded on
 * 2026-12-09 (three rounds). What no recording showed is marked
 * "unconfirmed" here and in docs/providers.md.
 *
 * - Chat pages are `/app` and `/app/<16 hex>`, with or without an account
 *   index (`/u/<n>/`). The id arrives 1.6 to 3 s after the first send,
 *   without a page load.
 * - The composer is a Quill editor (`.ql-editor`, not the `.ql-clipboard`
 *   beside it), one paragraph per line. Recorded with 12,149 characters and
 *   149 line breaks: the browser's text insertion in one call, the same one
 *   line at a time with a new paragraph between lines, and a paste each put
 *   the text in exactly, with no attachment. A paste lands about 30 ms after
 *   the event. An `insertText` input event inserts nothing. Each way is read
 *   back before the next is tried.
 * - Send and stop share one slot: the send button exists only while the
 *   composer holds text; the stop button while the model writes.
 * - The message list (`infinite-scroller.chat-history`) exists on an empty
 *   new chat already.
 * - A user message carries a hidden label ("You said " and the text, in the
 *   page's language); its visible lines are read instead.
 * - A reply ends when Stop is gone and `message-actions` is in the reply:
 *   both come in one change, about 300 ms after the last text change.
 * - Code blocks lose an unknown language tag such as `galamay` (the header
 *   reads "Code snippet"); a known one is read from the header label. The
 *   code is `pre > code` minus the one line break the site always adds.
 *   Single line breaks in paragraphs are kept as line breaks.
 * - Whether older turns of a long chat are loaded only when scrolling up is
 *   unconfirmed; Galamay never takes them for new messages either way.
 *
 * Only the Quill design was seen in any recording, on two accounts. A second
 * design of the page is reported to use a Lexical editor; it was not
 * recorded and is not supported. On it the Quill composer is not found, and
 * the side panel says so; where its editor (`[data-lexical-editor]`, an
 * unconfirmed selector) is shown, the panel names the page as a design
 * Galamay does not support.
 */
import type { ProviderSpec } from './spec.ts';

export const geminiProvider: ProviderSpec = {
  id: 'gemini',
  name: 'Gemini',
  matches: ['https://gemini.google.com/*'],
  origins: ['https://gemini.google.com'],
  paths: '^/(?:u/\\d+/)?app(?:/|$)',
  chatIdPattern: '^/(?:u/\\d+/)?app/([0-9a-f]{16})(?:[/?#]|$)',
  // Recorded live on 2026-12-09: the page title is "<conversation> - Google Gemini", or "Google Gemini" alone.
  titleNames: ['Google Gemini'],
  composer: {
    selector: 'rich-textarea div.ql-editor[contenteditable="true"]',
    kind: 'contenteditable',
    // A paste longer than the recorded 12,149 characters was not tried.
    insert: [{ via: 'execCommand' }, { via: 'lines' }, { via: 'paste', maxChars: 12_000 }],
  },
  // Generic: no recording shows an upload control.
  attach: 'generic',
  sendButton: '.send-button.submit button, button[aria-label="Send message"]',
  stopButton: '.send-button.stop button, button[aria-label="Stop response"]',
  messageList: 'infinite-scroller[data-test-id="chat-history-container"], infinite-scroller.chat-history, #chat-history',
  userMessage: 'user-query',
  assistantMessage: 'model-response',
  messageId: 'id',
  messageIdFrom: 'message-content',
  userText: { selector: '.query-text', lines: 'p.query-text-line' },
  // One line element per line sent (recorded); a sent instruction block or results message was not recorded.
  // The request: the whole `code-block` card with its "Code snippet" header (recorded).
  fold: { body: '.query-text', lines: ':scope > p.query-text-line', request: 'code-block' },
  assistantContent: 'message-content',
  replyDone: 'message-actions',
  replyIgnore: '.code-block-decoration, .cdk-visually-hidden, button',
  codeBlock: {
    block: 'code-block',
    code: 'pre > code',
    language: [{ text: '.code-block-decoration > span' }],
    trimTrailingNewline: true,
  },
  newChatButton: 'a[aria-label="New chat"], a[href="/app"]',
  states: {
    // Unconfirmed: the second design was never recorded.
    unsupported: '[data-lexical-editor]',
  },
  extract: 'markdown',
  settleMs: 1000,
  stallMs: 90_000,
};
