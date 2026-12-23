/**
 * Qwen (https://chat.qwen.ai), from the page as recorded on 2026-12-22 (one
 * new chat, signed in on a free account), and from first runs of Galamay on
 * it the same day. What neither showed is marked "unconfirmed" here and in
 * docs/providers.md.
 *
 * - Chat pages are `/` (a new chat) and `/c/<uuid>`; between the two the
 *   address is `/c/new-chat` for a second or two, which is no chat id. Other
 *   pages of the site were not visited and are left off. The page's title is
 *   always "Qwen", so no chat has a title.
 * - The composer is a plain textarea; its value with an `input` event takes
 *   line breaks. The send button is not in the page while the composer of the
 *   start page is empty. While a reply is written, a stop button is in its
 *   place.
 * - A user's text, exactly as typed, is in `p.user-message-content`, drawn in
 *   pieces of 5,120 characters. The box is cut off on screen, with a control
 *   that opens it, and holds the first two pieces only: of a message with
 *   14,044 characters 10,240 were in the page (seen live on 2026-12-23).
 * - A reply is the `.qwen-markdown` of the answer phase; the thinking card
 *   before it is not read. Thinking was seen to take 60 to 400 seconds. Its
 *   "Skip" control is never pressed. A reply is finished when the stop button
 *   is gone and the footer under it is there.
 * - A code box holds a plain `code` element with the exact text while it is
 *   written and at the end of the reply. Some seconds later (about 7 were
 *   seen) the site draws it again as a Monaco editor, which has no `code`
 *   element, draws only the lines in view and cuts very long lines. With a
 *   quick model the editor comes while the code is still written, and the
 *   `code` element never gets all of it (seen in the first runs). So the
 *   editor's lines are never read as code: the text comes from `code` while
 *   no editor is there, else from the page's own data (`fromPage`), and a
 *   reply with a box for which neither has a whole text is not passed on. Opening an earlier chat shows editors only for the
 *   boxes near the screen; those replies are not read again anyway.
 * - Signed-out pages, limits, bot checks and questions of the site were not
 *   recorded, and attaching files was not tried (unconfirmed).
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';
const BOX = 'pre.qwen-markdown-code';
const SIDE = '.message-input-right-button-send';

export const qwenProvider: ProviderSpec = {
  id: 'qwen',
  name: 'Qwen',
  matches: ['https://chat.qwen.ai/*'],
  origins: ['https://chat.qwen.ai'],
  paths: '^/(?:c/[^/]+/?)?$',
  newChatUrl: 'https://chat.qwen.ai/',
  chatIdPattern: `^/c/(${UUID})(?:[/?#]|$)`,
  composer: {
    selector: 'textarea.message-input-textarea',
    kind: 'textarea',
    insert: [{ via: 'value' }],
  },
  // Generic: no recording shows an upload control.
  attach: 'generic',
  sendButton: `${SIDE} button.send-button:not(.disabled)`,
  stopButton: 'button.stop-button',
  messageList: '#chat-message-container',
  userMessage: '.qwen-chat-message.qwen-chat-message-user',
  assistantMessage: '.qwen-chat-message.qwen-chat-message-assistant',
  userText: { selector: 'p.user-message-content', cut: '.chat-user-message-expand-toggle' },
  fold: { body: 'p.user-message-content', request: BOX },
  assistantContent: '.response-message-content.phase-answer .qwen-markdown',
  replyDone: '.response-message-footer',
  // The text must also hold still: whether the footer comes before the last words was not recorded.
  settleAfterDone: true,
  // Seen live on 2026-12-22: a request of 120 characters ended in a background tab with 37 of them drawn.
  drawsOnlyShown: true,
  codeBlock: {
    block: BOX,
    code: '.qwen-markdown-code-body code',
    language: [{ text: '.qwen-markdown-code-header-wrapper' }],
    redrawn: {
      editor: '.qwen-markdown-code-editor-viewport, .monaco-editor',
      writing: '.qwen-markdown-code-body-streaming',
      lines: '.view-line',
      fromPage: true,
    },
  },
  states: {},
  neverPress: '.qwen-chat-thinking-tool-status-card-wraper',
  model: '[aria-label="Select Model"]',
  extract: 'markdown',
  settleMs: 1500,
  // Thinking alone was seen to take up to 400 s.
  stallMs: 600_000,
};
