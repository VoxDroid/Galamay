/**
 * Kimi (https://www.kimi.ai), from the page as recorded on 2026-12-09 (a
 * free account, one new chat, four messages, and a third look at the
 * new-chat page). Only www.kimi.ai: www.kimi.com runs the same app with a
 * session of its own and was used only signed out, and the regional hosts
 * are not to be used. What no recording showed is marked "unconfirmed" here
 * and in docs/providers.md.
 *
 * - Chat pages are `/` (a new chat) and `/chat/<id>`. On the first send the
 *   address is first a pending `/chat/pa...` id, which is not hex and so is
 *   no chat id, then the real one about 2 s later with `?chat_enter_method=`.
 * - The composer is a Lexical editor. It takes an `insertText` input event,
 *   line breaks included; the browser's text insertion loses the line
 *   breaks, so it is never used. A paste over 4,000 bytes becomes a TXT
 *   attachment, so a paste is tried only up to 4,000 bytes. Enter sends.
 * - Send and stop are one element, `.send-button-container`, whose class
 *   gives its state: `disabled` (empty), none (ready), `loading` (just
 *   sent), `stop` (writing; a click stops), then `disabled` again.
 * - Turns are `.segment-user` and `.segment-assistant` in
 *   `.chat-detail-main`, which exists only on a chat page; there are no
 *   message ids. A reply starts with a collapsed "Thinking process" whose
 *   text is not in the page; only the answer markdown is read.
 * - A reply has no finished marker of its own: it ends when the control
 *   leaves `stop` and the text has not changed for 0.5 s (the final text was
 *   there about 0.5 s before, in every recorded reply).
 * - A code block's tag is its `language-<tag>` class (`language-plain` for
 *   none); the label shows known languages in capitals.
 * - Signed-out pages of www.kimi.ai, bot checks and limits were not seen;
 *   on www.kimi.com a signed-out send opens a sign-in dialog.
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';
// Recorded in the composer's card; its exact parent was not recorded, so it is not scoped.
const CONTROL = '.send-button-container';

/** A language part some addresses start with, as in /en or /zh-CN. */
const LANG = '[a-z]{2}(?:-[A-Za-z]{2,4})?';

export const kimiProvider: ProviderSpec = {
  id: 'kimi',
  name: 'Kimi',
  matches: ['https://www.kimi.ai/*'],
  origins: ['https://www.kimi.ai'],
  // 2026-12-15, seen live: the start page can sit under a language part, /en.
  paths: `^/(?:${LANG}/?)?(?:chat/[^/]+/?)?$`,
  newChatUrl: 'https://www.kimi.ai/',
  chatIdPattern: `^/(?:${LANG}/)?chat/(${UUID})(?:[/?#]|$)`,
  // 2026-12-15, seen live: the site's own page name, a long marketing line that starts "Kimi AI Official Site" and changes after that.
  // 2026-12-22: it now starts "Kimi AI with" and the newest model's name, with a line after it.
  noTitlePattern: '^Kimi AI (?:Official Site|with [^|]+ \\| )',
  // 2026-12-23, seen live: "Upgrade your plan" in the middle of the start page's header; a chat has nothing there.
  chipBelow: '.home-header-center .membership-upgrade',
  composer: {
    selector: '.chat-input .chat-input-editor[contenteditable="true"][data-lexical-editor="true"]',
    kind: 'contenteditable',
    // Never the browser's insertion: Lexical drops the line breaks with it.
    insert: [{ via: 'beforeinput' }, { via: 'paste', maxBytes: 4000 }],
  },
  // Generic: no recording shows an upload control.
  attach: 'generic',
  // 2026-12-22, read live on the start page: the picker's label.
  model: '.current-model .model-name',
  sendButton: `${CONTROL}:not(.disabled):not(.loading):not(.stop)`,
  stopButton: `${CONTROL}.stop`,
  messageList: '.chat-detail-main',
  userMessage: '.segment.segment-user',
  assistantMessage: '.segment.segment-assistant',
  userText: { selector: '.user-content__text' },
  // One text with real line breaks: no line elements, so a first message is hidden whole and Galamay shows the user's words after the chip.
  fold: { body: '.user-content__text', request: '.segment-code' },
  assistantContent: '.toolcall-rollup__tail .markdown-container > .markdown',
  replyIgnore: '.toolcall-flow, .segment-code-header, button',
  codeBlock: {
    block: '.segment-code',
    code: 'pre > code',
    language: [{ classPrefix: 'language-', selector: 'pre', strip: '^plain$' }],
  },
  // 2026-12-15, seen live: when the site is crowded it puts up its own dialog ("Got it" and "Upgrade"). Any dialog of the site's needs the
  // user; Galamay presses nothing in it.
  states: { needsUser: '.modal-mask [data-testid="confirm-dialog"]' },
  neverPress: '.modal-mask',
  extract: 'markdown',
  settleMs: 500,
  stallMs: 90_000,
};
