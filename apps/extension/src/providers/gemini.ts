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
 * Two designs of the page exist, and one chat is in one of them (the
 * site's start page has a two-way switch, Chat and Task, above the
 * composer). The spec above is the Chat design (the Quill composer);
 * `variants` holds the Task design, picked while its composer is shown (see
 * "Task design" below). The provider is one: the app never sees which design
 * a chat is in. Where the Chat design is shown, a Lexical editor that is not
 * the Task design's composer is still named as a design Galamay does not
 * support (the selector is unconfirmed).
 *
 * Since then the site has changed: on 2026-12-25 a Task chat on the live page
 * was drawn with the Chat design's elements (the Quill composer,
 * `user-query`, `model-response`, `message-actions`). What tells it apart is
 * the class `is-remy-mode` on `chat-window`, also on the start page once Task is
 * pressed. A Task reply has a line above it that sums up the work
 * (`spark-thinking-steps`), outside `message-content`. Gemini can ask a
 * question there: `remy-elicitation-card` takes the place of the composer, the
 * reply has no `message-actions` until it is answered, and the answer is a
 * user message of its own ("Responded to 1 question"). The card is only read,
 * never pressed. `spark-waiting-for-user-banner` was empty in every reply;
 * how a permission is asked for in this design was not seen (unconfirmed).
 *
 * Task design, recorded on 2026-12-15 from three saved pages only (the start
 * page with the switch, a Task start page, and a Task chat of ten turns with
 * three permission cards). Nothing of it was seen live. What those pages
 * show:
 * - The switch: two `gem-segmented-button` (`data-value` 0 Chat, 40 Task) in
 *   `.gem-segmented-button-row-channel`, each with a `button` whose
 *   `aria-pressed` reads true or false. It is on the Chat design's start page.
 *   The Task start page that was saved has no switch and no `rich-textarea`.
 *   Which composer the page shows right after Task is pressed is unconfirmed.
 * - Address: the same as the Chat design (`/app`, `/app/<16 hex>`, optional
 *   `/u/<n>/`); title "<conversation> - Google Gemini" as before.
 * - The composer is a Lexical editor, `div[role=textbox]` with
 *   `data-test-id="prompt-input"` and `data-lexical-editor`, an empty
 *   `<p><br></p>` when empty. How it takes text is unconfirmed: it is typed
 *   like Kimi's Lexical editor (an `insertText` input event, then a paste
 *   of at most 4,000 characters), and read back before sending.
 * - Send and stop: neither control was in any saved page (the composer was
 *   empty, and only a Dictate button was in the form). Both selectors are
 *   unconfirmed guesses from the Chat design's labels.
 * - Messages: `[data-chat-scrollport]` holds the turns and not the composer,
 *   also on the start page. A user turn is `section[data-test-id="user-query"]`
 *   and a reply `section[data-test-id="model-response"]`; both carry
 *   `aria-label` "You (turn N)" and "Gemini (turn N)" (language-bound, not
 *   used). No message id is on a turn; the 16-hex id on the wrapper of a
 *   turn belongs to the user turn and its reply together, and is not the
 *   chat's id. The first turn of the saved chat had no user turn in the page
 *   (why is unconfirmed).
 * - A user message is one `p` per line inside `div[dir] > div:first-child`; a
 *   blank line is a `p` holding one space; an address is a link whose text
 *   is the address. It is not drawn as markdown (no code, emphasis or list
 *   in any of nine messages), so the text is read by its lines. A long
 *   message has an "Expand" button in the second child of `div[dir]`; whether
 *   the page then holds all of the text is unconfirmed. How a fenced code
 *   block in a sent message is drawn is unconfirmed.
 * - A reply holds, in order and each optional: a collapsed thinking block (a
 *   button with `aria-controls` and a panel with `aria-hidden` and an id that
 *   ends "-content", whose text is in the page), the answer, a line with
 *   `role=status` (its meaning is unconfirmed), and a `role=toolbar` with
 *   the feedback buttons. Only the answer is read. All ten replies had
 *   `data-turn-status="settled"`, taken as the end of a reply; its value while
 *   the reply is written was not seen (unconfirmed). The text must then
 *   stay quiet for `settleMs`.
 * - Code: the only `pre` in the saved replies was inside a permission card
 *   (`pre > code`, no header, no trailing line break, no language). How a
 *   fenced `galamay` block of a reply is drawn is unconfirmed; it is read
 *   as a plain `pre`, and a request is folded from a `pre`.
 * - The site's own permission card, `[data-test-id="confirmation-action-card"]`
 *   with `confirmation-primary-button-0` ("Allow") and
 *   `confirmation-secondary-button-0` ("Don't allow"), sits inside a reply.
 *   An answered card stays in the page with both buttons `disabled`; the one
 *   waiting has them enabled. So the chat needs the user while an enabled
 *   decision button is in a card. Galamay NEVER presses anything in the card
 *   (`neverPress`), and leaves its text out of the reply it reads.
 * - Signed-out, limit and bot-check pages of the Task design were not seen
 *   (unconfirmed), and neither was whether older turns load only on scrolling.
 */
import type { ProviderSpec } from './spec.ts';

/** The Task design's composer. */
const COMPOSER_TASK = 'div[data-test-id="prompt-input"][data-lexical-editor="true"]';
/** "Sign in to keep chatting", over a guest's chat after a few messages. The "Sign in" banner is another element (`sign-in-nudge`). */
const GUEST_LIMIT = 'sign-in-nudge-dialog';
/** The site's own permission card: never pressed. */
const CARD = '[data-test-id="confirmation-action-card"]';
/** A question of Gemini's own in a Task chat, in the place of the composer, and the banner that says it waits: never pressed. */
const QUESTION = 'remy-elicitation-card';
const WAITING = 'spark-waiting-for-user-banner';

export const geminiProvider: ProviderSpec = {
  id: 'gemini',
  name: 'Gemini',
  matches: ['https://gemini.google.com/*'],
  origins: ['https://gemini.google.com'],
  paths: '^/(?:u/\\d+/)?app(?:/|$)',
  newChatUrl: 'https://gemini.google.com/app',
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
  // 2026-12-22, read live on the start page: the picker's label.
  model: '[data-test-id="bard-mode-menu-button"] .picker-primary-text',
  sendButton: '.send-button.submit button, button[aria-label="Send message"]',
  stopButton: '.send-button.stop button, button[aria-label="Stop response"]',
  // 2026-12-25, read live: a Task chat asks "Cancel response generation?" first.
  stopConfirm: 'response-generation-cancel-dialog button[data-test-id="confirm-cancel-button"]',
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
    // 2026-12-24, read live as a guest.
    signedOut: `${GUEST_LIMIT} [data-test-id="gem-dialog-title"]`,
    // 2026-12-25, read live: the question. The banner's content and the card in this design are unconfirmed.
    needsUser: `${QUESTION}, ${WAITING} > *, ${CARD} button[data-test-id*="-button-"]:not([disabled])`,
    needsUserAsks: true,
  },
  // The Task design marks the end of a reply with an attribute (see the variant).
  observe: ['data-turn-status'],
  // The Chat design is the Chat mode; the switch is on the start page.
  mode: 'chat',
  modeSwitch: {
    chat: 'gem-segmented-button[data-value="0"] button.gem-segmented-button-action',
    task: 'gem-segmented-button[data-value="40"] button.gem-segmented-button-action',
    pressed: 'aria-pressed',
  },
  // 2026-12-25, read live.
  taskMode: 'chat-window.is-remy-mode',
  // The site's own permission card and question, and a guest's sign-in dialog: never pressed, whatever else is decided.
  neverPress: `${CARD}, ${QUESTION}, ${WAITING}, ${GUEST_LIMIT}`,
  extract: 'markdown',
  settleMs: 1000,
  stallMs: 90_000,
  variants: [
    {
      id: 'task',
      when: COMPOSER_TASK,
      // 2026-12-15, from saved pages only: see the header. What was not seen is marked unconfirmed.
      spec: {
        mode: 'task',
        composer: {
          selector: `${COMPOSER_TASK}[contenteditable="true"]`,
          kind: 'contenteditable',
          // Lexical loses line breaks with the browser's insertion: an input event first, then a paste kept short (unconfirmed: neither was tried).
          insert: [{ via: 'beforeinput' }, { via: 'paste', maxChars: 4000 }],
        },
        // Unconfirmed: no saved page held a send or a stop control; these are the Chat design's labels.
        sendButton: 'form button[aria-label="Send message"], form button[type="submit"]',
        stopButton: 'form button[aria-label="Stop response"]',
        messageList: '[data-chat-scrollport]',
        userMessage: 'section[data-test-id="user-query"]',
        assistantMessage: 'section[data-test-id="model-response"]',
        // One `p` per line; the "Expand" control of a long message is in the second child of `div[dir]`.
        userText: { selector: 'div[dir] > div:first-child', lines: 'p', cut: 'div[dir] > div:nth-child(2) button' },
        // Unconfirmed: a request in a reply is a plain `pre`.
        fold: { body: 'div[dir] > div:first-child', lines: ':scope > p', request: 'pre' },
        // The whole turn is read, minus the thinking block (its panel, hidden or shown), the toolbar, the status line, buttons and the permission card.
        replyDone: '[data-turn-status="settled"]',
        settleAfterDone: true,
        replyIgnore: `button, [aria-hidden="true"], [id$="-content"], [role="toolbar"], [role="status"], ${CARD}`,
        newChatButton: 'a[data-test-id="new-chat-button"]',
        // The chat needs the user while a decision button of a card is enabled (an answered card has them disabled).
        states: { needsUser: `${CARD} button[data-test-id*="-button-"]:not([disabled])`, needsUserAsks: true },
      },
      without: ['messageId', 'messageIdFrom', 'assistantContent', 'codeBlock'],
    },
  ],
};
