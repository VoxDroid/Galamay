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
 * - 2026-12-15, seen live and in a saved page: the site draws the user's own
 *   text as markdown, as ChatGPT does. In the text element (`[data-bubble-text]`)
 *   a fenced code block is a code card (`[data-markdown-code]`: a `bdi` label
 *   with the language, a "Copy code" button, `pre > code`), the other lines are
 *   `p` and `ul > li`, so the fence lines and the list markers are not in the
 *   text any more and the card's label is. The text is read back as a reply is
 *   (`userText.markdown`, with the buttons and `data-pdf-exclude` parts left
 *   out) and compared by letters (`ownTextMatch: 'letters'`). Before this,
 *   Galamay's long first message never matched what it had sent, and the id
 *   judgement of a new chat ended "other" after 4 s with the reply lost.
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';

export const grokProvider: ProviderSpec = {
  id: 'grok',
  name: 'Grok',
  matches: ['https://grok.com/*'],
  origins: ['https://grok.com'],
  paths: '^/(?:c/[^/]+/?)?$',
  newChatUrl: 'https://grok.com/',
  chatIdPattern: `^/c/(${UUID})(?:[/?#]|$)`,
  // 2026-12-15: the chip sat on the chat's title in the page header at the top centre; 56 px puts it under the header.
  chipTop: 56,
  composer: {
    selector: 'form[data-composer] div[data-query-bar-editor][contenteditable="true"]',
    kind: 'contenteditable',
    // A paste longer than the recorded 12,000 characters was not tried.
    insert: [{ via: 'execCommand' }, { via: 'paste', maxChars: 12_000 }],
  },
  // Generic: the recording shows the attach button (data-testid="attach-button") but no file input and no taken file.
  attach: 'generic',
  // 2026-12-22, read live on the start page: the picker's label.
  model: '#model-select-trigger > span:first-child',
  sendButton: 'form[data-composer] button[data-testid="chat-submit"]',
  stopButton: 'button[data-testid="composer-stop"]',
  messageList: '[data-testid="chat-transcript-scroller"]',
  userMessage: 'div[data-user-message-row]',
  assistantMessage: 'div[id^="response-"]:not([data-user-message-row])',
  messageId: 'id',
  // Drawn as markdown (2026-12-15): a code card is read back as a fence with its language; what is not the user's text is left out.
  userText: { selector: '[data-bubble-text]', markdown: true, ignore: '[data-no-copy], [data-pdf-exclude], button' },
  // Markdown drops punctuation (list markers, fences), so a sent message is compared by its letters.
  ownTextMatch: 'letters',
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
