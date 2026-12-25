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
 * - 2026-12-15, seen live and in a saved page: the site draws the user's own
 *   text as markdown. A fenced code block becomes `pre > code[data-language]`
 *   inside the text element, so the fence lines and the language are no longer
 *   in the text; the other lines stay plain text with line breaks (a message
 *   with real markdown, saved earlier, is drawn as `p`, `h3`, `ul`). The text
 *   is read back as a reply is (`userText.markdown`), and compared by letters.
 * - 2026-12-15: a long user message is cut in the page itself: its text stops
 *   in the middle of a word after about 10,200 characters, and the site's own
 *   "Show more" button follows the text wrapper inside the message
 *   (`button[aria-expanded="false"][data-markdown-copy="exclude"]`, found by
 *   no word). While it is there, the start of the page's text counts as the
 *   message Galamay sent (`userText.cut`). The first message, with the
 *   instruction block, is cut this way: the block's end and the user's words
 *   are not in the page. Galamay never clicks the button.
 * - 2026-12-15, seen live and in a saved page: the site keeps the page left
 *   behind alive when a chat is opened and then New chat is pressed. Two
 *   `div[data-app-shell-active-page]` ("true" the one shown, "false" the kept
 *   one, with `display: none` wrappers) sit beside the sidebar, each with its
 *   own `main`, message box and old messages, the kept one first. Everything
 *   is looked for inside the page marked "true" (`root`), looked up again
 *   each time because the mark moves without a page load. The New chat
 *   button is also looked for outside it (the sidebar's lies outside).
 * - 2026-12-15, seen live and in a saved page: now and then the site writes two
 *   versions of a reply and asks "Which option do you prefer?". The turn holds
 *   `div[data-paragen-layer]` with the card (`[data-paragen-exit-chrome]`: tabs
 *   Option 1 and Option 2, "I prefer this option", "Skip") and both versions,
 *   each in a `role="region"`; the one not shown is `inert`, `aria-hidden` and
 *   `invisible`. Galamay presses "Skip" by itself (`skipCard`, a switch in the
 *   side panel, English wording only) and nothing else in the card; the
 *   version not shown is never read as the reply (`assistantIgnoreWithin`).
 *   Not yet confirmed live.
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';

export const chatGptProvider: ProviderSpec = {
  id: 'chatgpt',
  name: 'ChatGPT',
  matches: ['https://chatgpt.com/*'],
  origins: ['https://chatgpt.com'],
  paths: '^/(?:c/[^/]+/?)?$',
  newChatUrl: 'https://chatgpt.com/',
  chatIdPattern: `^/c/(${UUID})(?:[/?#]|$)`,
  // 2026-12-15: only the page shown; the kept one has its own message box and old messages.
  root: '[data-app-shell-active-page="true"]',
  // The mark moves between the pages without any other change the observer would see.
  observe: ['data-app-shell-active-page'],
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
  // Drawn as markdown: a code box is read back as a fence with its language. Cut when long: the site's "Show more" button (2026-12-15).
  userText: {
    selector: 'div[dir="auto"]',
    markdown: true,
    ignore: '[data-markdown-copy="exclude"]',
    cut: 'button[aria-expanded="false"][data-markdown-copy="exclude"]',
  },
  // Markdown drops punctuation (list markers, emphasis), so a sent message is compared by its letters.
  ownTextMatch: 'letters',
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
  // 2026-12-15, seen live: the site's own notices that it takes no more messages. Above the message box: a chat too long ("Context window
  // full", since 2026-12-25 "Chat memory full", with "New chat" and an upgrade button) and a wait ("Try again after" a time). In the chat, after the refused message: "You've
  // reached our limit of messages per hour", with "Retry". Told by their words (English only; unconfirmed in other languages). Galamay
  // presses nothing in them.
  states: {
    messageCapText: {
      selector: 'aside[role="status"], aside[role="alert"]',
      pattern: 'context window full|chat memory full|limit of messages per hour|try again after',
    },
    // 2026-12-15, seen live: now and then the site writes two versions of a reply and asks which is better ("I prefer this option",
    // "Skip"). The choice is the user's, except that Galamay presses Skip by itself (`skipCard`, unless the user turned that off).
    needsUser: '[data-paragen-layer="true"] [data-paragen-exit-chrome]',
    needsUserAsks: true,
  },
  neverPress: 'aside[role="status"], aside[role="alert"], [data-paragen-layer="true"]',
  // 2026-12-15, seen live, not yet confirmed live: Galamay presses "Skip" on the which-reply-is-better card, and nothing else in it (the tabs,
  // "I prefer this option"): `neverPress` bars the rest of the layer. The word is English only; with another language nothing is pressed.
  skipCard: { card: '[data-paragen-layer="true"] [data-paragen-exit-chrome]', button: 'button[type="button"]', text: '^skip$' },
  // The second version sits in the same layer, in a region that is `inert` and `aria-hidden="true"` while the other one is shown: it is never read as the reply.
  assistantIgnoreWithin: '[inert], [aria-hidden="true"]',
  extract: 'markdown',
  settleMs: 500,
  stallMs: 90_000,
};
