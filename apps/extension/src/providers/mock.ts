/**
 * The mock chat used by the tests (test/mock-chat). Development and test
 * builds only: the production build resolves `#providers` to
 * `registry.prod.ts`, which does not import this file, and a test checks the
 * production manifest and bundle for any trace of it.
 */
import type { ProviderSpec } from './spec.ts';

export const MOCK_CHAT_PORT = 47690;
export const MOCK_CHAT_ORIGIN = `http://127.0.0.1:${MOCK_CHAT_PORT}`;

export const mockProvider: ProviderSpec = {
  id: 'mock',
  name: 'Mock chat (test build only)',
  matches: [`${MOCK_CHAT_ORIGIN}/*`],
  origins: [MOCK_CHAT_ORIGIN],
  chatIdPattern: '^/c/([A-Za-z0-9_-]+)',
  composer: { selector: '#composer', kind: 'textarea' },
  attach: {
    via: ['input', 'drop'],
    input: '#file-input',
    added: '#attachments .file',
    refused: '#attach-refused',
    remove: '#attachments .file .remove',
    waitMs: 3000,
    verified: true,
  },
  sendButton: '#send',
  stopButton: '#stop',
  messageList: '#messages',
  userMessage: '#messages [data-role="user"]',
  assistantMessage: '#messages [data-role="assistant"]',
  messageId: 'data-message-id',
  assistantContent: '.msg-content',
  replyDone: '.msg-actions',
  replyCutOff: '.continue, [data-stopped]',
  replyIgnore: '.msg-actions',
  // A sent message is one text in `.msg-text`; with `?lines=1` the page draws it one `.msg-line` per line.
  // A reply's code block is a bare `pre` (with `code.language-<tag>`).
  fold: { body: '.msg-text', lines: ':scope > .msg-line', request: 'pre' },
  newChatButton: '#new-chat',
  states: {
    signedOut: '#signin-required',
    captcha: '#captcha-challenge',
    messageCap: '#message-cap-banner',
    needsUser: '#needs-user',
    error: '#error-banner',
  },
  extract: 'markdown',
  settleMs: 400,
  stallMs: 4000,
};

/**
 * The same mock chat on a second port, as a provider whose data object has no
 * chat id pattern and no message id: the adapter must tell conversations and
 * messages apart without either.
 */
export const MOCK_CHAT_NOID_PORT = 47691;
export const MOCK_CHAT_NOID_ORIGIN = `http://127.0.0.1:${MOCK_CHAT_NOID_PORT}`;

function withoutIds(p: ProviderSpec): ProviderSpec {
  const copy = { ...p };
  delete copy.chatIdPattern;
  delete copy.messageId;
  return copy;
}

export const mockNoIdProvider: ProviderSpec = {
  ...withoutIds(mockProvider),
  id: 'mock-noid',
  name: 'Mock chat without chat ids (test build only)',
  matches: [`${MOCK_CHAT_NOID_ORIGIN}/*`],
  origins: [MOCK_CHAT_NOID_ORIGIN],
};