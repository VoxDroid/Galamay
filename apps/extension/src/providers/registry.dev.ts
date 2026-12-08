/** Providers in development and test builds: the mock chat only. */
import { mockProvider } from './mock.ts';
import type { ProviderSpec } from './spec.ts';

export const PROVIDERS: readonly ProviderSpec[] = Object.freeze([mockProvider]);
export const BUILD_KIND: 'production' | 'development' = 'development';
