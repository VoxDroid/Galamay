import { defineConfig } from '@playwright/test';

// One worker: the tests share fixed localhost ports (the engine's 47615..47624
// and the mock chat's 47690), as the real extension would.
export default defineConfig({
  testDir: 'test/e2e',
  testMatch: '**/*.spec.ts',
  workers: 1,
  fullyParallel: false,
  timeout: 90_000,
  expect: { timeout: 10_000 },
  retries: 0,
  reporter: [['list']],
  globalSetup: './test/e2e/global-setup.ts',
  outputDir: 'test-results',
});
