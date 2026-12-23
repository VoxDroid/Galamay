/**
 * Builds the extension with Vite's JavaScript API.
 *
 *   node scripts/build.ts --mode production    -> dist/production   (the real chat sites only)
 *   node scripts/build.ts --mode development   -> dist/development  (mock chat provider)
 *   node scripts/build.ts --target firefox     -> dist/firefox       (the real chat sites, for Firefox)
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
import { buildFirefoxManifest, buildManifest, PATHS } from '../src/manifest.ts';
import { PUBLIC_DIR, syncSources } from './sync-assets.ts';
import type { ProviderSpec } from '../src/providers/spec.ts';

export type BuildMode = 'production' | 'development';
/** Chrome and Edge, or Firefox: the same sources, a different manifest and browser target. */
export type BuildTarget = 'chrome' | 'firefox';

/** The oldest browser each target is built for (Chrome: minimum_chrome_version; Firefox: FIREFOX_MIN_VERSION). */
const BROWSER_TARGET: Record<BuildTarget, string> = { chrome: 'chrome116', firefox: 'firefox128' };

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

export async function buildExtension(
  mode: BuildMode,
  outDirOrNothing?: string,
  target: BuildTarget = 'chrome',
  /** The Firefox add-on id; the one of the manifest when not given. */
  firefoxId?: string,
): Promise<string> {
  const outDir = outDirOrNothing ?? path.join(ROOT, 'dist', target === 'firefox' ? (mode === 'production' ? 'firefox' : 'firefox-development') : mode);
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
      target: BROWSER_TARGET[target],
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
    if (PROVIDERS.some((p) => p.codeBlock?.redrawn?.fromPage === true)) {
      const page = common();
      await build({
        ...page,
        root: ROOT,
        build: {
          ...page.build,
          lib: { entry: path.join(ROOT, 'src', 'page', 'code.ts'), formats: ['iife'], name: 'galamayPageCode', fileName: () => PATHS.pageCode },
        },
      });
    }
  }

  const manifest = target === 'firefox' ? buildFirefoxManifest(PROVIDERS, pkg.version, firefoxId) : buildManifest(PROVIDERS, pkg.version);
  await writeFile(path.join(outDir, 'manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`);
  return outDir;
}

function parseTarget(argv: string[]): BuildTarget {
  const i = argv.indexOf('--target');
  const target = i >= 0 ? argv[i + 1] : 'chrome';
  if (target !== 'chrome' && target !== 'firefox') {
    throw new Error(`unknown target ${String(target)}; use chrome or firefox`);
  }
  return target;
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
  const target = parseTarget(process.argv.slice(2));
  // Only a Firefox build has an add-on id; GALAMAY_FIREFOX_ID sets another than the one in the manifest.
  const firefoxId = process.env['GALAMAY_FIREFOX_ID'] || undefined;
  const out = await buildExtension(mode, undefined, target, firefoxId);
  console.log(`built ${mode} ${target} extension in ${path.relative(process.cwd(), out) || '.'}`);
}
