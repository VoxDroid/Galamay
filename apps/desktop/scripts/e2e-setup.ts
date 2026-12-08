// Prepares the end-to-end run on Windows: finds tauri-driver and fetches the
// Edge WebDriver whose version matches the installed WebView2 runtime (they
// must match exactly), into apps/desktop/.tools/. Run by `pnpm e2e`.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const APP = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const TOOLS = path.join(APP, '.tools');

/** The installed WebView2 runtime version, from the registry. */
export function webview2Version(): string {
  const keys = [
    'HKLM\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
    'HKLM\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
    'HKCU\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
  ];
  for (const key of keys) {
    try {
      const out = execFileSync('reg', ['query', key, '/v', 'pv'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
      const m = /pv\s+REG_SZ\s+([\d.]+)/.exec(out);
      if (m?.[1] && m[1] !== '0.0.0.0') return m[1];
    } catch {
      // try the next key
    }
  }
  throw new Error('The WebView2 runtime was not found in the registry.');
}

export function edgeDriverPath(version: string): string {
  return path.join(TOOLS, `msedgedriver-${version}`, 'msedgedriver.exe');
}

export function tauriDriverPath(): string {
  const p = path.join(os.homedir(), '.cargo', 'bin', 'tauri-driver.exe');
  if (!existsSync(p)) {
    throw new Error('tauri-driver is not installed. Run: cargo install tauri-driver --locked');
  }
  return p;
}

export function appPath(): string {
  return path.resolve(APP, '..', '..', 'target', 'release', 'galamay.exe');
}

async function fetchEdgeDriver(version: string): Promise<void> {
  const target = edgeDriverPath(version);
  if (existsSync(target)) return;
  const dir = path.dirname(target);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  const url = `https://msedgedriver.microsoft.com/${version}/edgedriver_win64.zip`;
  console.log(`downloading ${url}`);
  const res = await fetch(url);
  if (!res.ok) throw new Error(`could not download the Edge WebDriver ${version}: HTTP ${String(res.status)}`);
  const zip = path.join(dir, 'edgedriver_win64.zip');
  writeFileSync(zip, Buffer.from(await res.arrayBuffer()));
  execFileSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', 'Expand-Archive -LiteralPath $env:GM_ZIP -DestinationPath $env:GM_DIR -Force'],
    { env: { ...process.env, GM_ZIP: zip, GM_DIR: dir }, stdio: 'inherit' },
  );
  if (!existsSync(target)) throw new Error('the Edge WebDriver archive did not contain msedgedriver.exe');
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (process.platform !== 'win32') {
    throw new Error('The end-to-end suite drives the Windows build through tauri-driver and the Edge WebDriver.');
  }
  const version = webview2Version();
  await fetchEdgeDriver(version);
  tauriDriverPath();
  if (!existsSync(appPath())) throw new Error(`Build the app first (pnpm build): ${appPath()} is missing.`);
  console.log(`e2e: WebView2 ${version}, driver ${edgeDriverPath(version)}`);
}
