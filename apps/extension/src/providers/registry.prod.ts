/**
 * Providers in the production build: the chat sites whose pages were
 * recorded and whose specs are tested against fixtures of them (see
 * docs/providers.md for the level of testing of each).
 */
import { aiStudioProvider } from './aistudio.ts';
import { chatGptProvider } from './chatgpt.ts';
import { claudeAiProvider } from './claudeai.ts';
import { geminiProvider } from './gemini.ts';
import { grokProvider } from './grok.ts';
import type { ProviderSpec } from './spec.ts';

export const PROVIDERS: readonly ProviderSpec[] = Object.freeze([
  aiStudioProvider,
  geminiProvider,
  chatGptProvider,
  grokProvider,
  claudeAiProvider,
]);
export const BUILD_KIND: 'production' | 'development' = 'production';
