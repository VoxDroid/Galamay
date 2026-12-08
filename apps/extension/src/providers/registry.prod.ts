/**
 * Providers in the production build: the chat sites whose pages were
 * recorded and whose specs are tested against fixtures of them (see
 * docs/providers.md for the level of testing of each).
 */
import { aiStudioProvider } from './aistudio.ts';
import { geminiProvider } from './gemini.ts';
import type { ProviderSpec } from './spec.ts';

export const PROVIDERS: readonly ProviderSpec[] = Object.freeze([aiStudioProvider, geminiProvider]);
export const BUILD_KIND: 'production' | 'development' = 'production';
