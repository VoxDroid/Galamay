/**
 * Builds the extension with Vite's JavaScript API.
 *
 *   node scripts/build.ts --mode production    -> dist/production   (the real chat sites only)
 *   node scripts/build.ts --mode development   -> dist/development  (mock chat provider)
 *
 * Three kinds of output, each built the way Chrome needs it:
 *   - extension pages (side panel, pairing page): Svelte, ES modules
 *   - background service worker: one ES module file
 *   - content script: one classic script (IIFE); content scripts cannot be modules
 *
 * The mode decides which provider registry `#providers` resolves to. The
 * production registry does not import the mock provider, so no mock code can
 * reach the production bundle.
 */
import { readFile, rm, writeFile, mkdir } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { build, type InlineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { buildManifest, PATHS } from '../src/manifest.ts';
import { PUBLIC_DIR, syncSources } from './sync-assets.ts';
import type { ProviderSpec } from '../src/providers/spec.ts';

export type BuildMode = 'production' | 'development';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

export async function buildExtension(mode: BuildMode, outDir = path.join(ROOT, 'dist', mode)): Promise<string> {
  const registry = path.join(ROOT, 'src', 'providers', mode === 'production' ? 'registry.prod.ts' : 'registry.dev.ts');
  const { PROVIDERS } = (await import(pathToFileURL(registry).href)) as { PROVIDERS: readonly ProviderSpec[] };
  const pkg = JSON.parse(await readFile(path.join(ROOT, 'package.json'), 'utf8')) as { version: string };

  await rm(outDir, { recursive: true, force: true });
  await mkdir(outDir, { recursive: true });
  // Tokens, glyphs, fonts and icons from design/ into src/generated.
  syncSources();

  const common = (): InlineConfig => ({
    configFile: false,
    envDir: false,
    logLevel: 'warn',
    mode: 'production',
    resolve: { alias: { '#providers': registry } },
    build: {
      outDir,
      emptyOutDir: false,
      target: 'chrome116',
      minify: mode === 'production',
      sourcemap: mode === 'production' ? false : true,
      reportCompressedSize: false,
      copyPublicDir: false,
    },
  });

  // Extension pages.
  const pages = common();
  await build({
    ...pages,
    root: path.join(ROOT, 'src', 'ui'),
    base: './',
    // Fonts (with their licences) and icons, to /fonts and /icons.
    publicDir: PUBLIC_DIR,
    plugins: [svelte({ compilerOptions: { css: 'external' } })],
    build: {
      ...pages.build,
      modulePreload: { polyfill: false },
      copyPublicDir: true,
      rolldownOptions: {
        input: {
          sidepanel: path.join(ROOT, 'src', 'ui', 'sidepanel', 'index.html'),
          pair: path.join(ROOT, 'src', 'ui', 'pair', 'index.html'),
        },
      },
    },
  });

  // Background service worker.
  const bg = common();
  await build({
    ...bg,
    root: ROOT,
    build: {
      ...bg.build,
      lib: { entry: path.join(ROOT, 'src', 'background', 'index.ts'), formats: ['es'], fileName: () => PATHS.background },
    },
  });

  // Content script: only when the build has a provider to run on.
  if (PROVIDERS.length > 0) {
    const cs = common();
    await build({
      ...cs,
      root: ROOT,
      build: {
        ...cs.build,
        lib: {
          entry: path.join(ROOT, 'src', 'content', 'main.ts'),
          formats: ['iife'],
          name: 'galamayContentScript',
          fileName: () => PATHS.content,
        },
      },
    });
  }

  const manifest = buildManifest(PROVIDERS, pkg.version);
  await writeFile(path.join(outDir, 'manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`);
  return outDir;
}

function parseMode(argv: string[]): BuildMode {
  const i = argv.indexOf('--mode');
  const mode = i >= 0 ? argv[i + 1] : 'production';
  if (mode !== 'production' && mode !== 'development') {
    throw new Error(`unknown mode ${String(mode)}; use production or development`);
  }
  return mode;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const mode = parseMode(process.argv.slice(2));
  const out = await buildExtension(mode);
  console.log(`built ${mode} extension in ${path.relative(process.cwd(), out) || '.'}`);
}
