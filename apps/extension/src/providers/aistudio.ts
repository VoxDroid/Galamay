/**
 * Google AI Studio (https://aistudio.google.com), from the page as recorded
 * on 2026-12-09. What the recording did not show is marked "unconfirmed"
 * here and in docs/providers.md.
 *
 * - Chat pages are `/prompts/...`, with or without an account index
 *   (`/u/<n>/`). Elsewhere (library, apps, docs) the content script reads
 *   nothing.
 * - A temporary chat never gets an id: its address stays
 *   `/prompts/new_chat`. Conversations are then told apart by the New chat
 *   button and by leaving the chat pages. A saved prompt's id
 *   (`/prompts/<Drive file id>`) is unconfirmed: saving to Drive was declined
 *   during the recording.
 * - The prompt box is a textarea under Angular forms. Enter is a new line;
 *   Ctrl+Enter or the Run button sends. Run turns into Stop (same button)
 *   while the model writes; the stop state is told by its text, and by the
 *   icon name `progress_activity`, which does not depend on the language.
 * - Thought turns are separate model turns (`.activity-trace-turn`); they
 *   are not replies.
 * - The model turn gains `has-response-feedback` up to 2.75 s before the
 *   text is fully written out, so the reply ends only after that marker,
 *   with Run back, and 3 s without a text change.
 * - Code blocks keep their language tag in `ms-code-block[data-test-language]`;
 *   the code is `pre > code` exactly. Line breaks in paragraphs are `<br>`.
 * - User turns are drawn as markdown, so a sent text is recognised by its
 *   letters and digits. Turns scrolled out of view are emptied by the page.
 * - The Drive dialog after the first run is a `mat-dialog-container`:
 *   reported as needing the user, never clicked.
 * - The paid-tier gate (`ms-payment-gate-view`) is present but hidden in the
 *   page and was never seen active, so it is not used (unconfirmed).
 */
import type { ProviderSpec } from './spec.ts';

export const aiStudioProvider: ProviderSpec = {
  id: 'aistudio',
  name: 'Google AI Studio',
  matches: ['https://aistudio.google.com/*'],
  origins: ['https://aistudio.google.com'],
  paths: '^/(?:u/\\d+/)?prompts/',
  // Unconfirmed: the address of a prompt saved to Drive.
  chatIdPattern: '^/(?:u/\\d+/)?prompts/(?!new_chat)([A-Za-z0-9_-]{10,})(?:[/?#]|$)',
  composer: {
    selector: 'ms-prompt-box textarea[formcontrolname="promptText"]',
    kind: 'textarea',
    // Unconfirmed as a separate check: only real typing was recorded.
    insert: [{ via: 'value' }],
  },
  sendButton: 'ms-run-button button',
  stopButton: 'ms-run-button button',
  stopText: '\\bprogress_activity\\b|\\bStop\\b',
  sendKey: 'mod-enter',
  messageList: 'div.chat-session-content',
  userMessage: 'ms-chat-turn:has(> .chat-turn-container.user)',
  assistantMessage: 'ms-chat-turn:has(> .chat-turn-container.model:not(.activity-trace-turn))',
  messageId: 'id',
  userText: { selector: '.turn-content ms-prompt-chunk' },
  ownTextMatch: 'letters',
  assistantContent: '.turn-content',
  replyDone: '.has-response-feedback',
  settleAfterDone: true,
  replyIgnore: '.author-label, .turn-separator, .actions-container, mat-expansion-panel-header, button',
  codeBlock: {
    block: 'ms-code-block',
    code: 'pre > code',
    language: [{ attr: 'data-test-language' }],
  },
  newChatButton: 'button[aria-label="New chat"]',
  states: {
    needsUser: 'mat-dialog-container',
  },
  extract: 'markdown',
  settleMs: 3000,
  stallMs: 90_000,
};
