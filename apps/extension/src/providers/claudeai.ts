/**
 * claude.ai (https://claude.ai), a chat site, from the page as recorded on
 * 2026-12-09 (three rounds; the third wins where they differ). What no
 * recording showed is marked "unconfirmed" here and in docs/providers.md.
 *
 * - Chat pages are `/new` and `/chat/<uuid>`. The id is in the address
 *   about 20 ms after the send, before the reply starts. Project pages and
 *   the rest of the site are left alone.
 * - A new chat has no turn container until the first message, only the
 *   pane scroller.
 * - The composer is a Tiptap editor (`[data-testid="chat-input"]`). The
 *   browser's text insertion and an `insertText` input event take 12,000
 *   characters as text. A paste stays text up to 4,095 characters and
 *   becomes an attachment from 4,096, so a paste is used only up to 4,000.
 *   Enter sends. Text left in the composer survives a reload.
 * - Each message is an `article[data-transcript-row]`. The reply's text is
 *   `[data-reply-words]`; a hidden heading and a status row in the same node
 *   are not part of it.
 * - The final text arrives in the same change that sets
 *   `data-is-streaming="false"`, so that attribute ends the reply.
 * - Code blocks keep their language in a `language-` class; an untagged
 *   block has none. Single line breaks in paragraphs are `<br>`.
 * - The weekly-usage banner above the composer does not block it and is not
 *   treated as a limit; what the page shows at 100% is unconfirmed.
 * - Signed-out and bot-check pages were not recorded (unconfirmed).
 * - 2026-12-15: seen in a saved page, the new chat link carries the label
 *   "New chat", so it is found by that label as well as by its address.
 * - 2026-12-15, seen live and in a saved page: the site draws the user's own
 *   text as markdown. In `[data-testid="user-message"]` the lines are
 *   `span > div > p[dir=ltr]` (one `p` per paragraph, `br` for the line
 *   breaks inside it), a fenced block is a plain `div > div > pre > code`
 *   with no language, no label and no group role (so it is not the reply's
 *   `codeBlock`), and a list is `ul > li` with the markers gone. The text is
 *   read back as a reply is (`userText.markdown`) and compared by letters
 *   with a fence's language tag left out (`ownTextMatch: 'letters'`), so the
 *   long first message matches what was sent and no longer only by the
 *   tolerant rule. The fold's lines are those children of the inner `div`
 *   (`:scope > p` of before is kept for the older drawing).
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';

export const claudeAiProvider: ProviderSpec = {
  id: 'claudeai',
  name: 'claude.ai',
  matches: ['https://claude.ai/*'],
  origins: ['https://claude.ai'],
  paths: '^/(?:new|chat/[^/]+)/?$',
  newChatUrl: 'https://claude.ai/new',
  chatIdPattern: `^/chat/(${UUID})(?:[/?#]|$)`,
  // Unverified: the name these pages put after the conversation's title.
  titleNames: ['Claude'],
  // 2026-12-15, seen live: a new chat was told as titled "New chat".
  // 2026-12-22, seen live: a new chat's page is now called "New session".
  noTitle: ['New chat', 'New session'],
  composer: {
    selector: 'div[data-testid="chat-input"][contenteditable="true"]',
    kind: 'contenteditable',
    insert: [{ via: 'execCommand' }, { via: 'beforeinput' }, { via: 'paste', maxChars: 4000 }],
    attachment: '[data-testid="file-thumbnail"]',
    // Unconfirmed: where the remove control sits relative to the thumbnail.
    attachmentRemove: '[data-testid="file-thumbnail"] button[aria-label^="Remove"]',
  },
  // Unverified: a pasted file is taken as the same thumbnail a long pasted text becomes (recorded);
  // pasting a file was not recorded. A file that does not show up sends nothing.
  attach: {
    via: ['paste'],
    added: '[data-testid="file-thumbnail"]',
    remove: '[data-testid="file-thumbnail"] button[aria-label^="Remove"]',
    verified: false,
  },
  // 2026-12-22, read live on the start page: the picker's label, without the effort beside it.
  model: '[data-testid="model-selector-dropdown"] .truncate',
  sendButton: 'button[data-testid="chat-input-send"]',
  stopButton: 'button[data-testid="chat-input-stop"]',
  messageList: '[data-testid="transcript-list"], article[data-transcript-row]',
  userMessage: '[data-cds="UserMessage"]',
  // Drawn as markdown (2026-12-15): code boxes read back as fences, buttons and a box's label left out.
  userText: { selector: '[data-testid="user-message"]', markdown: true, ignore: 'button, [data-chrome]' },
  // Markdown drops punctuation (list markers, fences) and the user's code box has no language, so a sent message is compared by its letters.
  ownTextMatch: 'letters',
  // One <p> per paragraph, <br> between its lines, inside `span > div` (2026-12-15; before, directly in the message);
  // a list is `ul` and a code box a `div`, each one line of the fold.
  // The request: the whole code group with its copy button and label (recorded).
  fold: {
    body: '[data-testid="user-message"]',
    lines: ':scope > p, :scope > span > div > *',
    request: 'div[role="group"]:has(pre)',
  },
  assistantMessage: '[data-testid="assistant-message"]',
  messageId: 'data-turn-key',
  assistantContent: '[data-reply-words="true"]',
  replyDone: '[data-is-streaming="false"]',
  observe: ['data-is-streaming'],
  replyIgnore:
    'h3.sr-only, [data-testid="TurnStatus"], [data-testid="message-actions"], [data-chrome], [data-find-omitted], button',
  codeBlock: {
    block: 'div[role="group"]:has(pre)',
    code: 'pre > code',
    language: [{ classPrefix: 'language-', selector: 'pre > code' }],
  },
  newChatButton: 'a[href="/new"], a[aria-label="New chat"]',
  // 2026-12-15, from a saved page: at the message limit the site marks the row above the message box and puts up a dialog ("Not now" and a
  // plans button). Galamay presses nothing in either.
  states: { messageCap: '[data-composer-send-blocked], [data-perf-overlay="message_limit_modal"]' },
  neverPress: '[data-composer-send-blocked], [data-perf-overlay="message_limit_modal"]',
  extract: 'markdown',
  settleMs: 500,
  stallMs: 90_000,
};
