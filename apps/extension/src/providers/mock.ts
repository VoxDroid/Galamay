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
  sendButton: '#send',
  stopButton: '#stop',
  messageList: '#messages',
  userMessage: '#messages [data-role="user"]',
  assistantMessage: '#messages [data-role="assistant"]',
  assistantContent: '.msg-content',
  replyDone: '.msg-actions',
  replyCutOff: '.continue, [data-stopped]',
  replyIgnore: '.msg-actions',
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
