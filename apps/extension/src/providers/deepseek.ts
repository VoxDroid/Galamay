/**
 * DeepSeek (https://chat.deepseek.com), from the page as recorded on
 * 2026-12-09 (one new chat, six messages, the free default model). What no
 * recording showed is marked "unconfirmed" here and in docs/providers.md:
 * clicking stop, DeepThink output, and every page that is not a chat.
 *
 * - Chat pages are `/` (a new chat) and `/a/chat/s/<uuid>`; the address
 *   changes straight to the chat's own on the first send, with no temporary
 *   id. Other pages of the site were not visited and are left off.
 * - The composer is a plain textarea. Its value with an `input` event takes
 *   12,000 characters as text. A paste of more than 2,000 characters becomes
 *   a file chip, so Galamay never pastes. The site takes about 40,000
 *   characters in one message: a longer text is refused before anything is
 *   typed. Enter sends.
 * - Send and stop are one round control with no label or text. It is
 *   disabled with an empty composer and after a reply; while the reply is
 *   awaited it shows a spinner, and while it is written it is enabled with
 *   the composer empty. With text in the composer, enabled, it is Send.
 * - The transcript is a virtualised list: only the turns on screen are in
 *   the page, so older turns leave it. Each turn is an item with
 *   `data-virtual-list-item-key`; a second, narrow list on the right repeats
 *   every user message without that attribute, so every selector here
 *   requires it. The keys are list keys (a reply's changes from negative to
 *   positive once it is written), not message ids, so none is used to find
 *   or follow a message. A user row's key is only compared (`rowKey`): the
 *   list takes older rows out of the page and draws them again as new
 *   elements when the user scrolls, so a key seen before is history, and a
 *   row is never new because of how many rows the page holds. Seen live
 *   2026-12-15: user rows have negative keys counting down by 2, replies
 *   positive ones counting up by 2 (read as opaque strings).
 * - A user message is one text with its line breaks, not rendered as
 *   markdown. A reply is `.ds-markdown`; it is finished when its action bar
 *   (with "Read aloud") is there and the control is back to Send. The text
 *   does not change after that.
 * - A code block has no `code` element: the code is the text of `pre`, and
 *   the language is only the banner text ("text" for none), next to Copy and
 *   Download.
 * - The page's own web search ("Search", or "Smart Search" on some loads) is
 *   on after every page load. Galamay never clicks it; the side panel says
 *   while it is on.
 * - Signed-out, bot-check and limit pages were not seen (unconfirmed).
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';
/** The one round send and stop control (recorded classes; it has no label). */
const ROUND = 'div[role="button"].ds-button--primary.ds-button--circle';
/** A turn of the main list; the outline on the right has no list keys. */
const ITEM = '[data-virtual-list-item-key]';

export const deepSeekProvider: ProviderSpec = {
  id: 'deepseek',
  name: 'DeepSeek',
  matches: ['https://chat.deepseek.com/*'],
  origins: ['https://chat.deepseek.com'],
  paths: '^/(?:a/chat/s/[^/]+/?)?$',
  newChatUrl: 'https://chat.deepseek.com/',
  chatIdPattern: `^/a/chat/s/(${UUID})(?:[/?#]|$)`,
  // 2026-12-15, seen live: this was told as the title of a chat, also once the chat had its id.
  noTitle: ['DeepSeek - Into the Unknown'],
  composer: {
    selector: 'textarea[name="search"]',
    kind: 'textarea',
    // Never a paste: over 2,000 characters the site makes it a file chip.
    insert: [{ via: 'value' }],
    // The cap reported for free input; the recording typed 12,000 characters without one.
    maxChars: 40_000,
  },
  // Generic: no recording shows an upload control.
  attach: 'generic',
  sendButton: `${ROUND}:not(.ds-button--disabled)`,
  // Enabled with an empty composer (writing), or showing the spinner (waiting for the first words).
  stopButton: `${ROUND}:not(.ds-button--disabled), ${ROUND}:has(.ds-loading)`,
  stopOnlyWhileComposerEmpty: true,
  messageList: `.ds-virtual-list:has(${ITEM})`,
  userMessage: `${ITEM}:has(.ds-collapsible-text)`,
  // 2026-12-15, seen live: the list drops the older rows from the page; a row drawn again has its key, so it is not a new message.
  rowKey: 'data-virtual-list-item-key',
  assistantMessage: `${ITEM}:not(:has(.ds-collapsible-text))`,
  userText: { selector: '.ds-collapsible-text > div > span' },
  // One text with real line breaks: no line elements, so a first message is hidden whole and Galamay shows the user's words after the chip.
  fold: { body: '.ds-collapsible-text', request: '.md-code-block' },
  assistantContent: '.ds-markdown',
  replyDone: '[aria-label="Read aloud"]',
  // The marker is required: while the user types during a reply the control reads as Send.
  settleAfterDone: true,
  replyIgnore: '.md-code-block-banner-wrap, [role="button"]',
  codeBlock: {
    block: '.md-code-block',
    code: 'pre',
    language: [{ text: '.md-code-block-banner span', strip: '^text$' }],
  },
  webSearchOn: { selector: 'div.ds-toggle-button[aria-pressed="true"]', text: 'search' },
  observe: ['aria-pressed'],
  // 2026-12-15, seen live: sent too fast, the site refuses the message and writes this under its bubble (English only; unconfirmed in other languages).
  states: { messageCapText: { selector: 'span', pattern: '^messages too frequent', inRow: true, retry: { afterMs: 20_000, times: 3, whileShown: true } } },
  extract: 'markdown',
  // 2026-12-15: a reply was seen finished while its code box was still empty; the text must hold still this long.
  settleMs: 1200,
  stallMs: 90_000,
};
