/**
 * Google AI Studio (https://aistudio.google.com), from the page as recorded
 * on 2026-12-09 (three rounds). What no recording showed is marked
 * "unconfirmed" here and in docs/providers.md.
 *
 * - Chat pages are `/prompts/...`, with or without an account index
 *   (`/u/<n>/`). Elsewhere (library, apps, docs) the content script reads
 *   nothing.
 * - A temporary chat never gets an id: its address stays
 *   `/prompts/new_chat`. Conversations are then told apart by the New chat
 *   button and by leaving the chat pages. A saved prompt's id
 *   (`/prompts/<Drive file id>`) is unconfirmed: saving to Drive was declined
 *   during the recordings.
 * - The prompt box is a textarea under Angular forms. Its value set through
 *   the element's setter plus an `input` event is taken exactly, 12,149
 *   characters with line breaks included, and Run is enabled about 60 ms
 *   later. Enter is a new line; Ctrl+Enter or the Run button sends. Run turns
 *   into Stop (same button) while the model writes; the stop state is told by
 *   its text, and by the icon name `progress_activity`, which does not depend
 *   on the language.
 * - A new chat has no message list until the first send (`div.chat-session-content`
 *   appears then); it is looked up again on every change.
 * - Thought turns are separate model turns (`.activity-trace-turn`); they
 *   are not replies.
 * - The model turn gains `has-response-feedback` when Run is back, while the
 *   text is still being typed out for about 1.1 s more, so the reply ends
 *   only after that marker, with Run back, and 3 s without a text change.
 * - Code blocks keep their language tag in `ms-code-block[data-test-language]`;
 *   the code is `pre > code` exactly. Line breaks in paragraphs are `<br>`.
 *   List markers are drawn by CSS only (each item is wrapped:
 *   `ul > ms-cmark-node > li`), and inline code is `span.inline-code`, not
 *   `code`. Icon names (edit, more_vert, thumb_up) are text in the turn and
 *   are left out with the buttons and icons that hold them.
 * - User turns are drawn as markdown, so a sent text is recognised by its
 *   letters and digits, and the text Galamay is sending also by its first
 *   and last letters (a code fence in it is drawn as a code box, whose tag
 *   and header change its letters). Turns scrolled out of view are emptied
 *   by the page.
 * - Live on 2026-12-09: a new user turn is drawn first with only its menu
 *   icon ("more_vert"); its prompt chunk, with the text, comes 20 to 150 ms
 *   later. Until then the turn has no text and is looked at again.
 * - The Drive dialog after the first run is a `mat-dialog-container`:
 *   reported as needing the user, never clicked.
 * - The paid-tier gate (`ms-payment-gate-view`) is present but hidden in the
 *   page and was never seen active, so it is not used (unconfirmed). The
 *   signed-out page was not recorded (unconfirmed).
 */
import type { ProviderSpec } from './spec.ts';

export const aiStudioProvider: ProviderSpec = {
  id: 'aistudio',
  name: 'Google AI Studio',
  matches: ['https://aistudio.google.com/*'],
  origins: ['https://aistudio.google.com'],
  paths: '^/(?:u/\\d+/)?prompts/',
  newChatUrl: 'https://aistudio.google.com/prompts/new_chat',
  // Unconfirmed: the address of a prompt saved to Drive.
  chatIdPattern: '^/(?:u/\\d+/)?prompts/(?!new_chat)([A-Za-z0-9_-]{10,})(?:[/?#]|$)',
  // Unverified: the name these pages put after the conversation's title.
  titleNames: ['Google AI Studio'],
  // The page's own header, with its token counter, sits under the chip's usual place.
  chipTop: 68,
  composer: {
    selector: 'ms-prompt-box textarea[formcontrolname="promptText"]',
    kind: 'textarea',
    insert: [{ via: 'value' }],
  },
  // Generic: the recording shows the attach button ('Insert images, videos, audio, or files') but no file input and no taken file.
  attach: 'generic',
  // 2026-12-22, read live on the start page: the picker's label.
  model: 'ms-model-selector .model-selector-card .title',
  sendButton: 'ms-run-button button',
  stopButton: 'ms-run-button button',
  stopText: '\\bprogress_activity\\b|\\bStop\\b',
  sendKey: 'mod-enter',
  messageList: 'div.chat-session-content',
  userMessage: 'ms-chat-turn:has(> .chat-turn-container.user)',
  assistantMessage: 'ms-chat-turn:has(> .chat-turn-container.model:not(.activity-trace-turn))',
  messageId: 'id',
  // The turn is drawn first with only its menu icon; the prompt chunk comes 20 to 150 ms later.
  // A code fence in the sent text is drawn as a code box with a header of icon names.
  userText: {
    selector: '.turn-content ms-prompt-chunk',
    ignore: 'button, mat-icon, .material-symbols-outlined, mat-expansion-panel-header',
  },
  // The sent text drawn as markdown: paragraphs, lists and code boxes are the children of the
  // chunk's root node (recorded for a plain message; the block's code fence was seen live drawn
  // as a code box). A sent block or results message was not recorded.
  // The request: the whole `ms-code-block` with its expansion header (recorded).
  fold: { body: '.turn-content ms-prompt-chunk', lines: ':scope ms-cmark-node.user-chunk > *', request: 'ms-code-block' },
  ownTextMatch: 'letters',
  assistantContent: '.turn-content',
  replyDone: '.has-response-feedback',
  settleAfterDone: true,
  // 2026-12-25, seen live: a reply that ended in a background tab had its end mark and no text; the text was drawn in pieces once the tab was shown.
  drawsOnlyShown: true,
  replyIgnore:
    '.author-label, .turn-separator, .actions-container, mat-expansion-panel-header, button, mat-icon, .material-symbols-outlined',
  codeBlock: {
    block: 'ms-code-block',
    code: 'pre > code',
    language: [{ attr: 'data-test-language' }],
  },
  inlineCode: 'span.inline-code',
  newChatButton: 'button[aria-label="New chat"]',
  states: {
    needsUser: 'mat-dialog-container',
  },
  extract: 'markdown',
  settleMs: 3000,
  stallMs: 90_000,
};
