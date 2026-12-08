import { defineConfig } from '@playwright/test';

// One worker: the extension only looks for the engine on 47615..47624 and the
// mock chat provider only matches http://127.0.0.1:47690, so tests share
// fixed ports and run one after another.
export default defineConfig({
  testDir: 'specs',
  testMatch: '**/*.spec.ts',
  workers: 1,
  fullyParallel: false,
  timeout: 120_000,
  expect: { timeout: 15_000 },
  retries: 0,
  reporter: [['list'], ['json', { outputFile: '.out/results.json' }]],
  globalSetup: './lib/global-setup.ts',
  outputDir: '.out/test-results',
});
