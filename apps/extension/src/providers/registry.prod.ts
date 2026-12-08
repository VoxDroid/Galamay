/**
 * Providers in the production build. Empty on purpose: no real provider's
 * selectors have been verified yet, and the side panel says so.
 */
import type { ProviderSpec } from './spec.ts';

export const PROVIDERS: readonly ProviderSpec[] = Object.freeze([]);
export const BUILD_KIND: 'production' | 'development' = 'production';
