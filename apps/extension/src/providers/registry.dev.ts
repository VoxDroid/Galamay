/**
 * Providers in development and test builds: the mock chat, with and without
 * chat ids, and the chat sites of the production build (the browser tests
 * serve fixtures of them at their real addresses).
 */
import { aiStudioProvider } from './aistudio.ts';
import { chatGptProvider } from './chatgpt.ts';
import { claudeAiProvider } from './claudeai.ts';
import { geminiProvider } from './gemini.ts';
import { grokProvider } from './grok.ts';
import { mockNoIdProvider, mockProvider } from './mock.ts';
import type { ProviderSpec } from './spec.ts';

export const PROVIDERS: readonly ProviderSpec[] = Object.freeze([
  mockProvider,
  mockNoIdProvider,
  aiStudioProvider,
  geminiProvider,
  chatGptProvider,
  grokProvider,
  claudeAiProvider,
]);
export const BUILD_KIND: 'production' | 'development' = 'development';
