/**
 * ChatGPT (https://chatgpt.com), from the page as recorded on 2026-12-09
 * (three rounds; the third wins where they differ). What no recording showed
 * is marked "unconfirmed" here and in docs/providers.md.
 *
 * - Chat pages are `/` (a new chat) and `/c/<uuid>`. After the first send
 *   the address is first `/c/local-chatgpt%3A<uuid>`, a temporary id that
 *   does not match, then `/c/<uuid>` about half a second later. GPT and
 *   project chats (`/g/<name>/c/<uuid>`) were not seen and are left off.
 * - The composer is the ProseMirror editor in `form[data-chatgpt-composer]`;
 *   there is no textarea any more (`#prompt-textarea` is gone). It is found
 *   by its form, class and role, not by its label, which follows the page's
 *   language. The browser's text insertion takes 12,000 characters as text;
 *   a paste of that length becomes an attachment, and an `insertText` input
 *   event does nothing, so only the first is used. Enter sends.
 * - The send button exists only while the composer holds text (a submit
 *   button in the form); the stop button replaces it while the reply is
 *   written. Its label "Stop" is the only recorded hook (unconfirmed in
 *   other languages).
 * - A new chat has no transcript until the first message. Each exchange is
 *   one `[data-virtualized-turn]`; turns out of view are unmounted.
 * - The reply's text is in `[data-dil-response]` while streaming and when
 *   done. `[data-response-body]` appears with the done markers, in one
 *   change with the stop button going; the text is complete before that.
 * - Code blocks come from two renderers: a plain one (`code[data-language]`
 *   in `[data-code-block-source]`, no `pre`), and a highlighted one whose
 *   exact code is in the `data-chatgpt-copy-code` attribute and whose
 *   language is only a display label. Single line breaks in paragraphs stay
 *   literal line breaks.
 * - Replies may be shaped by the account's custom instructions.
 * - Signed-out, bot-check and limit pages were not recorded (unconfirmed).
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';

export const chatGptProvider: ProviderSpec = {
  id: 'chatgpt',
  name: 'ChatGPT',
  matches: ['https://chatgpt.com/*'],
  origins: ['https://chatgpt.com'],
  paths: '^/(?:c/[^/]+/?)?$',
  chatIdPattern: `^/c/(${UUID})(?:[/?#]|$)`,
  composer: {
    selector: 'form[data-chatgpt-composer] div.ProseMirror[contenteditable="true"][role="textbox"]',
    kind: 'contenteditable',
    insert: [{ via: 'execCommand' }],
  },
  // Generic: the recording shows the attach button ('Add files and more') but no file input and no taken file.
  attach: 'generic',
  sendButton: 'form[data-chatgpt-composer] button[type="submit"]',
  stopButton: 'form[data-chatgpt-composer] button[aria-label="Stop"]',
  messageList: '[data-virtualized-turn]',
  userMessage: '[data-user-message-bubble]',
  userText: { selector: 'div[dir="auto"]' },
  // One text with its line breaks (recorded): no line elements, so a first message is hidden whole and Galamay shows the user's words after the chip.
  // The request: the whole `[data-code-block]` box with its header and controls (recorded).
  fold: { body: 'div[dir="auto"]', request: '[data-code-block]' },
  assistantMessage: '[data-chatgpt-assistant-response]',
  assistantContent: '[data-dil-response]',
  replyDone: '[data-response-body]',
  replyIgnore: '[data-markdown-copy="exclude"], h4[data-conversation-role], button',
  codeBlock: {
    block: '[data-code-block]',
    codeAttr: { selector: '[data-chatgpt-copy-code]', name: 'data-chatgpt-copy-code' },
    code: '[data-code-block-source] code, pre > code',
    language: [
      { attr: 'data-language', selector: 'code[data-language]', strip: '^plaintext$' },
      { text: '[data-markdown-copy="exclude"] > div:first-of-type' },
    ],
  },
  newChatButton: 'button[aria-label="New chat"]',
  states: {},
  extract: 'markdown',
  settleMs: 500,
  stallMs: 90_000,
};
