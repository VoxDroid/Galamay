/** Providers in development and test builds: the mock chat only, with and without chat ids. */
import { mockNoIdProvider, mockProvider } from './mock.ts';
import type { ProviderSpec } from './spec.ts';

export const PROVIDERS: readonly ProviderSpec[] = Object.freeze([mockProvider, mockNoIdProvider]);
export const BUILD_KIND: 'production' | 'development' = 'development';
