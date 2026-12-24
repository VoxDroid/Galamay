import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  resolve: { conditions: ['browser'] },
  test: {
    include: ['test/unit/**/*.test.ts'],
    environment: 'jsdom',
    setupFiles: ['test/unit/setup.ts'],
    testTimeout: 30_000,
    // `pnpm coverage`: every source file counts, also one no test loads.
    coverage: {
      provider: 'v8',
      include: ['src/**/*.{ts,svelte}'],
      // `src/generated` is a copy made by the build (i18n/src): it is measured there,
      // but for `Tr.svelte`, which only a package with the Svelte compiler can measure.
      exclude: ['**/*.d.ts', 'src/generated/**/*.ts'],
      reporter: ['text-summary', 'json-summary', 'json'],
      reportsDirectory: 'coverage',
    },
  },
});
