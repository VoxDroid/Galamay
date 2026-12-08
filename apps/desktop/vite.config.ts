import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 5179, strictPort: true, host: 'localhost' },
  build: {
    target: 'es2023',
    outDir: 'dist',
    emptyOutDir: true,
    // Fonts and images stay files, never data: URLs (the CSP allows 'self' only).
    assetsInlineLimit: 0,
    // No inline module-preload polyfill script.
    modulePreload: { polyfill: false },
    sourcemap: false,
  },
});
