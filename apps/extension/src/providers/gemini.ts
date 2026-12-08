/**
 * Gemini (https://gemini.google.com), from the page as recorded on
 * 2026-12-09. What the recording did not show is marked "unconfirmed" here
 * and in docs/providers.md.
 *
 * - Chat pages are `/app` and `/app/<16 hex>`, with or without an account
 *   index (`/u/<n>/`). The id arrives about 3 s after the first send,
 *   without a page load.
 * - The composer is a Quill editor (`.ql-editor`, not the `.ql-clipboard`
 *   beside it), one paragraph per line. How it takes text from a script is
 *   unconfirmed: only real typing was recorded. The ways are tried in the
 *   order Quill suggests (one line at a time, then the browser's insertion,
 *   then a short paste), each read back.
 * - Send and stop share one slot: `.send-button.submit` exists only while
 *   the composer holds text; `.send-button.stop` while the model writes.
 * - A user message carries a hidden label ("You said " and the text, in the
 *   page's language); its visible lines are read instead.
 * - A reply ends when Stop is gone and `message-actions` is in the reply.
 * - Code blocks lose an unknown language tag such as `galamay` (the header
 *   reads "Code snippet"); a known one is read from the header label. The
 *   code is `pre > code` minus the one line break the site always adds.
 *   Single line breaks in paragraphs are kept as line breaks.
 *
 * A second design of the Gemini page exists and is not supported: it was
 * not recorded. On it the composer above is not found, and the side panel
 * says so. Once a selector that tells that design apart is recorded, it goes
 * into `states.unsupported` and the panel names it as not supported.
 */
import type { ProviderSpec } from './spec.ts';

export const geminiProvider: ProviderSpec = {
  id: 'gemini',
  name: 'Gemini',
  matches: ['https://gemini.google.com/*'],
  origins: ['https://gemini.google.com'],
  paths: '^/(?:u/\\d+/)?app(?:/|$)',
  chatIdPattern: '^/(?:u/\\d+/)?app/([0-9a-f]{16})(?:[/?#]|$)',
  composer: {
    selector: 'rich-textarea div.ql-editor[contenteditable="true"]',
    kind: 'contenteditable',
    // Unconfirmed: none of these was tried on the site (re-recording asked for).
    insert: [{ via: 'lines' }, { via: 'execCommand' }, { via: 'paste', maxChars: 4000 }],
  },
  sendButton: '.send-button.submit button, button[aria-label="Send message"]',
  stopButton: '.send-button.stop button, button[aria-label="Stop response"]',
  messageList: 'infinite-scroller.chat-history, #chat-history',
  userMessage: 'user-query',
  assistantMessage: 'model-response',
  messageId: 'id',
  messageIdFrom: 'message-content',
  userText: { selector: '.query-text', lines: 'p.query-text-line' },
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
  states: {},
  extract: 'markdown',
  settleMs: 1000,
  stallMs: 90_000,
};
