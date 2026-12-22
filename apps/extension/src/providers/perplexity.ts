/**
 * Perplexity (https://www.perplexity.ai), from the page as recorded on
 * 2026-12-22 (one new chat, signed in on a free account), and from runs of
 * Galamay on the site that day and the next. What neither showed is marked
 * "unconfirmed" here and in docs/providers.md.
 *
 * - Chat pages are `/` (a new chat) and `/session/<uuid>`, whose uuid is the
 *   chat's id. Between the two the address is `/search/new/<uuid>` for some
 *   seconds, with another uuid: a temporary address and no id. The title
 *   becomes the start of the question. Other pages of the site were not
 *   visited and are left off.
 * - The site needs an account: signed out, a question is taken and then a
 *   dialog "Sign in to continue using Perplexity" covers the page. The
 *   dialog is told by that line, in English only; that it is marked
 *   `role="dialog"` is unconfirmed. Galamay presses nothing in it.
 * - The composer is a Lexical editor. Typed text was taken; how it takes
 *   line breaks was not recorded, so what was found for Kimi (also Lexical)
 *   is used (unconfirmed).
 * - Send is "Submit" and while a reply is written "Stop response (Esc)".
 *   Only these English labels were seen: in another language of the page
 *   neither is found (unconfirmed).
 * - No message ids were seen. A user's text is drawn as markdown and is
 *   whole in the page although the site shows "Show more".
 * - A reply is `.prose` inside the block marked `data-workflow-final-text`.
 *   Buttons (Copy, Share and more) come after it at its end, but where they
 *   sit in the page was not recorded: a reply is finished when the stop
 *   button is gone and the text stayed the same for a while.
 * - A code box is `pre > figure`, the language in its caption ("text" when
 *   none) and the whole text in `code`, one long line included.
 * - "Search" is pressed by default, so the site searches the web; the side
 *   panel says while it is. Galamay never presses it, nor "Computer". What
 *   the marks of sources look like inside a reply was not recorded.
 * - The model button reads "Model" when the site chooses, which is no name,
 *   so no model is shown.
 * - A used up free limit (seen live on 2026-12-23) shows a dialog "You've
 *   reached your free search limit" and, once that is closed, a line over the
 *   message box, "Your free searches will reset in a few hours". Submit is no
 *   longer there to press. Both are told by their words, in English only;
 *   Galamay presses neither Upgrade nor the dialog's cross.
 * - Attaching files, bot checks and questions of the site were not seen
 *   (unconfirmed).
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';
const EDITOR = 'div[contenteditable="true"][data-lexical-editor="true"][role="textbox"]';
const BOX = 'pre.not-prose:has(> figure)';
const USER = 'div[class~="group/user-bubble"]';
/** The site's place for a line of its own over the message box. */
const UPSELL = '[data-upsell-slot="ask.input"]';

export const perplexityProvider: ProviderSpec = {
  id: 'perplexity',
  name: 'Perplexity',
  matches: ['https://www.perplexity.ai/*'],
  origins: ['https://www.perplexity.ai'],
  paths: '^/(?:(?:session|search/new)/[^/]+/?)?$',
  newChatUrl: 'https://www.perplexity.ai/',
  chatIdPattern: `^/session/(${UUID})(?:[/?#]|$)`,
  composer: {
    selector: EDITOR,
    kind: 'contenteditable',
    // As Kimi: the editor's own input event, a short paste if that did not take.
    insert: [{ via: 'beforeinput' }, { via: 'paste', maxBytes: 4000 }],
  },
  // Generic: no recording shows an upload control.
  attach: 'generic',
  sendButton: 'main button[aria-label="Submit"]',
  stopButton: 'main button[aria-label="Stop response (Esc)"]',
  messageList: `main:has(${USER})`,
  userMessage: USER,
  assistantMessage: 'div[class~="group/final-text"][data-workflow-final-text]',
  userText: { selector: 'div.whitespace-pre-wrap', markdown: true },
  ownTextMatch: 'letters',
  fold: { body: 'div.whitespace-pre-wrap', request: BOX },
  assistantContent: 'div.prose[data-renderer="lm"]',
  codeBlock: {
    block: BOX,
    code: 'figure code',
    language: [{ text: 'figcaption > span', strip: '^text$' }],
  },
  webSearchOn: { selector: 'button[aria-label="Search"][aria-pressed="true"]' },
  observe: ['aria-pressed'],
  states: {
    signedOutText: { selector: '[role="dialog"]', pattern: 'sign in to continue using perplexity' },
    messageCapText: { selector: `[role="dialog"] h2, ${UPSELL} div`, pattern: "^you.ve reached your free search limit|^your free searches will reset" },
  },
  neverPress: `[role="dialog"], ${UPSELL}`,
  extract: 'markdown',
  // No marker of its own: the stop button gone and the text quiet this long.
  settleMs: 2000,
  stallMs: 120_000,
};
