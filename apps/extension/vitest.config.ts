import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';

const ROOT = path.dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  plugins: [svelte()],
  resolve: {
    alias: { '#providers': path.join(ROOT, 'src', 'providers', 'registry.dev.ts') },
    // Tests in jsdom that mount a component need Svelte's browser build; node tests are not touched.
    conditions: ['browser'],
  },
  test: {
    include: ['test/unit/**/*.test.ts', 'test/build/**/*.test.ts'],
    environment: 'node',
    // The status chip imports its styles as strings (?inline); the tests check them.
    css: true,
    testTimeout: 60_000,
    // `pnpm coverage`: every source file counts, also one no test loads.
    coverage: {
      provider: 'v8',
      include: ['src/**/*.{ts,svelte}'],
      // `src/generated` is a copy made by the build (i18n/src): measured there, `Tr.svelte` with the window.
      exclude: ['**/*.d.ts', 'src/generated/**'],
      reporter: ['text-summary', 'json-summary', 'json'],
      reportsDirectory: 'coverage',
    },
  },
});
