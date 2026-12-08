/**
 * Builds the extension's development build (with the mock chat provider)
 * into tests/e2e/.out/extension, so the suite never touches the extension's
 * own dist folder.
 */
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { EXTENSION_DIR, REPO_ROOT } from '../lib/paths.ts';

export async function buildDevExtension(): Promise<string> {
  const buildScript = path.join(REPO_ROOT, 'apps', 'extension', 'scripts', 'build.ts');
  const mod = (await import(pathToFileURL(buildScript).href)) as {
    buildExtension: (mode: 'development' | 'production', outDir?: string) => Promise<string>;
  };
  return mod.buildExtension('development', EXTENSION_DIR);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const out = await buildDevExtension();
  console.log(`built development extension in ${out}`);
}
