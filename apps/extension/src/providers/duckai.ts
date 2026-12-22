/**
 * Duck.ai (https://duck.ai), from the page as recorded on 2026-12-22 (one
 * chat of two messages, no account, the model GPT-6 Luna). Galamay has not
 * been run on the site itself yet. What the recording did not show is marked
 * "unconfirmed" here and in docs/providers.md.
 *
 * - The site works without an account, so there is no signed-out state.
 * - The path is always `/`; a chat's id is in the query (`/?chatID=<uuid>`).
 *   Anything else there is a new chat. When the address changes after the
 *   first send was not measured. The chat on duckduckgo.com was not looked
 *   at and is left off.
 * - The composer is a textarea; its value with an `input` event takes line
 *   breaks. Whether Enter sends was not recorded (unconfirmed).
 * - Send is the submit button of the composer's form, found also without its
 *   English label. That it is the only one there is unconfirmed.
 * - The Stop button is always in the page and enabled only while a reply is
 *   written; only its English label tells it. A reply's row of actions is
 *   there while it is written, so it is no end mark: a reply is finished when
 *   Stop is disabled again. In another language of the page Stop is not found,
 *   so no reply is taken as finished and none is passed on (unconfirmed).
 * - A turn may hold more than one answer ("2nd Opinion", "Switch model");
 *   only the one marked `data-activeresponse="true"` is read (unconfirmed).
 *   Its heading with the model's name is not part of its text.
 * - A code box holds one element per line in `code`, with no line break
 *   between them (`codeBlock.linePerElement`). Whether an empty line is an
 *   empty element or one with a line break is unconfirmed; both are read.
 * - The model is named by the heading of the last reply, and on the start
 *   page by the picker, which writes it shorter ("6 Luna").
 * - The site's class names are random and are not used.
 * - Attaching files, the daily limit, bot checks, questions of the site and
 *   a stopped reply were not seen (unconfirmed).
 */
import type { ProviderSpec } from './spec.ts';

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';
const COMPOSER = 'textarea[name="user-prompt"]';
const STOP = 'button[type="button"][aria-label="Stop generating"]';
const USER = 'div[data-testid="user-message"][data-user-prompt="true"]';
const ACTIVE = 'div[data-activeresponse="true"]';
/** The text of a user message: the one paragraph in its row. */
const USER_TEXT = 'div > div > p';
const BOX = 'div[data-streamdown="code-block"]';
/** The model's name over the last reply; on a page with no reply, the picker. */
const MODEL = `${ACTIVE}:not(:has(~ ${ACTIVE})) div[id^="heading-"], body:not(:has(${ACTIVE})) button[data-testid="model-picker-button"]`;

export const duckAiProvider: ProviderSpec = {
  id: 'duckai',
  name: 'Duck.ai',
  matches: ['https://duck.ai/*'],
  origins: ['https://duck.ai'],
  paths: '^/$',
  newChatUrl: 'https://duck.ai/',
  chatIdPattern: `^/\\?(?:[^#]*?&)??chatID=(${UUID})(?=[&#]|$)`,
  // The start page's long name; a chat's title is its own, with nothing after it.
  noTitlePattern: '^Duck\\.ai by DuckDuckGo',
  composer: {
    selector: COMPOSER,
    kind: 'textarea',
    insert: [{ via: 'value' }],
  },
  // Generic: the page has a file input, attaching was not tried.
  attach: 'generic',
  sendButton: `form:has(${COMPOSER}) button[type="submit"], button[type="submit"][aria-label="Send"]`,
  stopButton: `${STOP}:not([disabled]):not([aria-disabled="true"])`,
  messageList: `div:has(> ${USER})`,
  userMessage: USER,
  assistantMessage: `div[id*="assistant-message-"][data-activeresponse="true"]`,
  userText: { selector: USER_TEXT },
  fold: { body: USER_TEXT, request: BOX },
  assistantContent: 'div[data-citation-scope="true"]',
  // The page's own end mark: the Stop button disabled again. It is beside the chat, so the whole body is looked in.
  replyDone: `${STOP}[disabled], ${STOP}[aria-disabled="true"]`,
  replyDoneScope: 'body',
  // The row of a reply may be there a moment before Stop is enabled: the text must also hold still.
  settleAfterDone: true,
  codeBlock: {
    block: BOX,
    code: '[data-streamdown="code-block-body"] code',
    linePerElement: true,
    language: [{ attr: 'data-language' }],
  },
  states: {},
  // Only Send and Stop are pressed; "2nd Opinion", "Switch model" and the model's controls never.
  neverPress: '[data-message-actions="true"], [data-testid="model-picker-button"], [data-testid="duckai-reasoning-button"], [data-testid="duckai-attach-button"]',
  observe: ['data-activeresponse'],
  model: MODEL,
  extract: 'markdown',
  settleMs: 1200,
  // Slower models and reasoning were not recorded: a long wait before the site is taken to need the user.
  stallMs: 180_000,
};
