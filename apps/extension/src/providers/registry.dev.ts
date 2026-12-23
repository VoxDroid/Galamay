/**
 * Providers in development and test builds: the mock chat, with and without
 * chat ids, and the chat sites of the production build (the browser tests
 * serve fixtures of them at their real addresses).
 */
import { aiStudioProvider } from './aistudio.ts';
import { chatGptProvider } from './chatgpt.ts';
import { claudeAiProvider } from './claudeai.ts';
import { deepSeekProvider } from './deepseek.ts';
import { duckAiProvider } from './duckai.ts';
import { geminiProvider } from './gemini.ts';
import { grokProvider } from './grok.ts';
import { kimiProvider } from './kimi.ts';
import { mistralProvider } from './mistral.ts';
import { openRouterProvider } from './openrouter.ts';
import { perplexityProvider } from './perplexity.ts';
import { qwenProvider } from './qwen.ts';
import { mockNoIdProvider, mockProvider } from './mock.ts';
import { t3ChatProvider } from './t3chat.ts';
import { zaiProvider } from './zai.ts';
import type { ProviderSpec } from './spec.ts';

export const PROVIDERS: readonly ProviderSpec[] = Object.freeze([
  mockProvider,
  mockNoIdProvider,
  aiStudioProvider,
  geminiProvider,
  chatGptProvider,
  grokProvider,
  claudeAiProvider,
  deepSeekProvider,
  mistralProvider,
  kimiProvider,
  openRouterProvider,
  t3ChatProvider,
  zaiProvider,
  perplexityProvider,
  qwenProvider,
  duckAiProvider,
]);
export const BUILD_KIND: 'production' | 'development' = 'development';
