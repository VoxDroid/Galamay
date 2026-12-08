import { defineConfig } from 'vitest/config';

// The end-to-end suite drives the real built app through tauri-driver, one
// test file at a time (one app instance at a time).
export default defineConfig({
  test: {
    include: ['test/e2e/**/*.e2e.ts'],
    environment: 'node',
    fileParallelism: false,
    sequence: { concurrent: false },
    testTimeout: 180_000,
    hookTimeout: 180_000,
    reporters: ['verbose'],
  },
});
