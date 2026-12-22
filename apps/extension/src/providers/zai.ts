/**
 * Z.ai (https://chat.z.ai), from the page as recorded on 2026-12-22 (one new
 * chat, signed in on a free account, and as a guest), and from a first run of
 * Galamay on it the same day (instructions, calls, approvals, results). What
 * neither showed is marked "unconfirmed" here and in docs/providers.md.
 *
 * - Chat pages are `/` (a new chat) and `/c/<uuid>`; the address becomes the
 *   chat's own about 0.4 s after the first send. Other pages of the site were
 *   not visited and are left off. It works signed in and as a guest, so there
 *   is no signed-out state.
 * - The composer is a plain textarea (`#chat-input`); its value with an
 *   `input` event takes line breaks. Enter right after such a value was not
 *   taken once, and Galamay sends with the button anyway.
 * - The send button has an id. While a reply is written its place holds a
 *   button without the id, labelled "Stop": only that English label tells it
 *   (how the row of controls is built was not recorded), so in another
 *   language the page is not seen as writing (unconfirmed).
 * - Every message row has `id="message-<uuid>"`; the empty element
 *   `message-<uuid>-start` inside a row is not one. A user row has the class
 *   `user-message` and its text, exactly as typed, is one text node in
 *   `[data-user-bubble]`, whole although the box is cut off on screen. Then a
 *   button ("Show full message") follows the text inside the same element.
 * - In a background tab a press of the send button does nothing visible: the
 *   text stays in the box, and the message goes out when the tab is shown.
 * - A reply is `.chat-markdown`; the thinking before it is behind a button
 *   ("Thought Process") and its text is not in the page. The reply is
 *   finished when its row gets the actions Copy and Regenerate, at the moment
 *   the send button is back. Their labels may follow the page's language
 *   (unconfirmed).
 * - A code box holds `pre > code` with whole lines; the language is in
 *   `data-lang` and the `language-` class (both without one for a plain box,
 *   where the label reads "text").
 * - With no capacity the reply row holds a red box in the place of a reply,
 *   has Copy and Regenerate all the same, and a dialog "Currently in peak
 *   hours" (Cancel, Upgrade) comes. Such a row is never a finished reply;
 *   the box in the last row is told as the site's message limit, by its
 *   colour class, so any other error the site writes in that box is told the
 *   same way. A used up daily quota comes in the same box, with the dialog
 *   "Quota exhausted" (seen live on 2026-12-22). The dialog marks the page
 *   behind it `aria-hidden`. Galamay presses nothing in it.
 * - The model button's second line is the effort, which is left out of the
 *   name; how the two lines are built was not recorded.
 * - A chat's page title was seen only as "New Chat | Z.ai - Advanced AI
 *   Chatbot ..."; a named chat is taken to be titled the same way
 *   (unconfirmed).
 * - Attaching files was not tried. No bot check or question was seen
 *   (unconfirmed).
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';
/** The red box in a reply row when the site does not answer. */
const REFUSED = '[class~="bg-red-600/10"]';
/** A code box with its label and Copy button. */
const BOX = 'div.relative[dir="ltr"]:has(> div > .app-code[data-code-view])';

export const zaiProvider: ProviderSpec = {
  id: 'zai',
  name: 'Z.ai',
  matches: ['https://chat.z.ai/*'],
  origins: ['https://chat.z.ai'],
  paths: '^/(?:c/[^/]+/?)?$',
  newChatUrl: 'https://chat.z.ai/',
  chatIdPattern: `^/c/(${UUID})(?:[/?#]|$)`,
  noTitle: ['New Chat'],
  noTitlePattern: '^Z\\.ai - Advanced ',
  titleTail: '\\s*\\|\\s*Z\\.ai - Advanced [^|]*',
  composer: {
    selector: 'textarea#chat-input',
    kind: 'textarea',
    insert: [{ via: 'value' }],
  },
  // Generic: the recording shows an upload control, attaching was not tried.
  attach: 'generic',
  sendButton: 'button#send-message-button',
  // English only: see above.
  stopButton: 'form button[aria-label="Stop"]',
  messageList: '#messages-container',
  userMessage: 'div.user-message[id^="message-"]',
  assistantMessage: 'div[id^="message-"]:not(.user-message):has(.chat-assistant)',
  // A long message has the site's "Show full message" button inside the bubble, after the whole text.
  userText: { selector: '[data-user-bubble="true"]', ignore: 'button' },
  fold: { body: '[data-user-bubble="true"]', request: BOX },
  // When the AI runs a tool of the site's in the middle, the reply goes on in a second element after it (seen live). The
  // thinking and such a tool's row stand beside them in boxes of their own.
  assistantContent: '.markdown-prose > .chat-markdown',
  assistantContentAll: true,
  // Not in a row the site refused: that one has the same actions.
  replyDone: `[id^="message-"]:not(:has(${REFUSED})) [aria-label="Regenerate"]`,
  codeBlock: {
    block: BOX,
    code: 'pre.app-code-pre > code',
    language: [{ attr: 'data-lang', selector: '.app-code' }, { classPrefix: 'language-', selector: '[class^="language-"]' }],
  },
  states: { messageCapText: { selector: REFUSED, pattern: '.', inRow: true } },
  neverPress: '[role="dialog"]',
  model: 'button.modelSelectorButton',
  modelFirstLine: true,
  extract: 'markdown',
  settleMs: 800,
  // Thinking was seen to take up to a minute before the first words.
  stallMs: 180_000,
};
