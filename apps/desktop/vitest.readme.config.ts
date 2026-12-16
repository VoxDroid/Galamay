import { defineConfig } from 'vitest/config';

// The README's screenshots, taken from the real built app (`pnpm readme:shots`).
export default defineConfig({
  test: {
    include: ['test/readme/**/*.shots.ts'],
    environment: 'node',
    fileParallelism: false,
    testTimeout: 180_000,
    hookTimeout: 180_000,
    reporters: ['verbose'],
  },
});
