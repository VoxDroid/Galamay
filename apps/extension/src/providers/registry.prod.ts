/**
 * Providers in the production build: the chat sites whose pages were
 * recorded and whose specs are tested against fixtures of them (see
 * docs/providers.md for the level of testing of each).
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
import { t3ChatProvider } from './t3chat.ts';
import { zaiProvider } from './zai.ts';
import type { ProviderSpec } from './spec.ts';

export const PROVIDERS: readonly ProviderSpec[] = Object.freeze([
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
export const BUILD_KIND: 'production' | 'development' = 'production';
