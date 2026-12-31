// Ready-made connections: for programs people often connect, what to start
// or which address to use, and what to do on the other side. Each command is
// the one its maker gives. Nothing here is started or saved until the user
// switches it on, on the Tools page.
import { tr } from '../generated/i18n/tr.ts';
import { lastPart } from './paste.ts';
import type { ServerConfig } from './types.ts';

/** A program that starts servers, looked for in PATH. `null`: part of Windows. */
export interface Launcher {
  name: string;
  /** What the user installs to have it. */
  from: string;
  /** The command that installs it on Windows. */
  install: string;
  /** How to install it on Linux and macOS: a command, or where to get it. */
  elsewhere: { command: string } | { text: string };
}

const UVX: Launcher = {
  name: 'uvx',
  from: 'uv',
  install: 'winget install --id=astral-sh.uv -e',
  elsewhere: { command: 'curl -LsSf https://astral.sh/uv/install.sh | sh' },
};
const NPX: Launcher = {
  name: 'npx',
  from: 'Node.js',
  install: 'winget install OpenJS.NodeJS.LTS',
  elsewhere: { text: tr("Get it from nodejs.org, or with your system's package manager.") },
};

export interface Step {
  text: string;
  /** A command for a terminal, shown with Copy. */
  command?: string;
}

interface Common {
  /** The server's name in Galamay, which the AI sees; also its id for `detect_programs`. */
  name: string;
  /** What tells a saved server apart as this one, whatever it is named: the package it runs, or the address. */
  mark: string;
  title: string;
  detail: string;
  /** Who makes it. */
  maker: string;
  steps: readonly Step[];
  /** Something to ask a chat once it is connected. */
  ask: string;
  callSecs?: number;
  /** A limit worth knowing before starting. */
  note?: string;
  /** The steps are for Windows only, so it is not offered elsewhere. */
  windowsOnly?: boolean;
  /** What to do in the other program, said on the card while it is not connected. */
  there?: string;
  /** Said of a connected one, where being connected does not show that the other program is ready. */
  still?: string;
}

export type ReadyServer = Common &
  (
    | { kind: 'program'; launcher: Launcher | null; program: string; args: readonly string[]; env?: Readonly<Record<string, string>> }
    | { kind: 'address'; url: string; token?: { label: string; needed: boolean } }
  );

export const READY_SERVERS: readonly ReadyServer[] = [
  {
    kind: 'program',
    name: 'blender',
    mark: 'mcp-for-blender',
    there: tr('Open Blender, then press Start in its MCP tab.'),
    still: tr('It works while Blender is open and its MCP tab is started.'),
    title: 'Blender',
    detail: tr('Build and change the scene you have open.'),
    maker: tr('MCP for Blender, a community project'),
    launcher: UVX,
    program: 'uvx',
    args: ['mcp-for-blender'],
    env: { DISABLE_TELEMETRY: 'true' },
    callSecs: 300,
    steps: [
      { text: tr('Open a terminal and run this. It puts an add-on into Blender.'), command: 'uvx mcp-for-blender install-addon' },
      { text: tr('In Blender, open Edit, Preferences, Add-ons, search for "MCP for Blender" and tick it.') },
      { text: tr('Move the mouse over the 3D view, press N, open the "MCP for Blender" tab and press its start button. Do this each time you open Blender.') },
    ],
    ask: tr('Look at my Blender scene, then add a simple wooden table with four chairs.'),
    note: tr('It can run any Python code in Blender, so save your scene first.'),
  },
  {
    kind: 'program',
    name: 'roblox',
    mark: 'mcp.bat',
    there: tr('Open your place in Roblox Studio.'),
    still: tr('It works while your place is open in Roblox Studio.'),
    title: 'Roblox Studio',
    detail: tr('Read and change the place you have open.'),
    maker: 'Roblox',
    launcher: null,
    windowsOnly: true,
    program: 'cmd',
    args: ['/c', '%LOCALAPPDATA%\\Roblox\\mcp.bat'],
    steps: [
      { text: tr('Open your place in Roblox Studio, then open Assistant.') },
      { text: tr("In Assistant's settings, under MCP Servers, turn on \"Enable Studio as MCP server\".") },
    ],
    ask: tr('List what is in the Workspace of my open Roblox place.'),
  },
  {
    kind: 'program',
    name: 'browser',
    mark: '@playwright/mcp',
    title: tr('A web browser'),
    detail: tr('Open pages, click and fill in forms in a browser window of its own.'),
    maker: tr('Playwright, by Microsoft'),
    launcher: NPX,
    program: 'npx',
    args: ['-y', '@playwright/mcp@latest'],
    steps: [],
    ask: tr('Open example.com in the browser and tell me what the page says.'),
    note: tr('It is not your own browser window. If you sign in to a site there, the AI can use that account.'),
  },
  {
    kind: 'program',
    name: 'chrome',
    mark: 'chrome-devtools-mcp',
    title: 'Chrome DevTools',
    detail: tr('Find out why a web page you are building is slow or broken.'),
    maker: 'Google',
    launcher: NPX,
    program: 'npx',
    args: ['-y', 'chrome-devtools-mcp@latest', '--no-usage-statistics'],
    steps: [{ text: tr('Have Google Chrome installed. A Chrome window of its own opens when the AI first uses it.') }],
    ask: tr('Open http://localhost:3000 in Chrome and tell me which errors the console shows.'),
  },
  {
    kind: 'program',
    name: 'documents',
    mark: 'markitdown-mcp',
    title: tr('Documents to text'),
    detail: tr('Read PDF, Word, Excel and PowerPoint files.'),
    maker: tr('MarkItDown, by Microsoft'),
    launcher: UVX,
    program: 'uvx',
    args: ['markitdown-mcp'],
    steps: [],
    ask: tr('Read the PDF in my folder and give me a summary.'),
    note: tr('It can read any file you can, not only those in your granted folders, so look at the path in each question.'),
  },
  {
    kind: 'address',
    name: 'context7',
    mark: 'https://mcp.context7.com/',
    title: tr('Programming guides'),
    detail: tr('Look up the current documentation of code libraries.'),
    maker: tr('Context7, by Upstash'),
    url: 'https://mcp.context7.com/mcp',
    token: { label: tr('API key (optional, for more use)'), needed: false },
    steps: [],
    ask: tr('Look up how to make a button in Svelte 5.'),
  },
  {
    kind: 'address',
    name: 'github',
    mark: 'https://api.githubcopilot.com/mcp',
    title: 'GitHub',
    detail: tr('Read and change your repositories, issues and pull requests.'),
    maker: 'GitHub',
    url: 'https://api.githubcopilot.com/mcp/',
    token: { label: tr('Access token'), needed: true },
    steps: [
      { text: tr('On github.com, open Settings, Developer settings, Personal access tokens, Fine-grained tokens, and make a token. Give it only the repositories and rights the AI should have.') },
    ],
    ask: tr('List the open issues of my newest GitHub repository.'),
  },
  {
    kind: 'address',
    name: 'figma',
    mark: 'http://127.0.0.1:3845/',
    there: tr('Open your file in Figma and turn on its desktop MCP server.'),
    title: 'Figma',
    detail: tr('Read the design you have selected in the Figma desktop app.'),
    maker: 'Figma',
    url: 'http://127.0.0.1:3845/mcp',
    steps: [
      { text: tr('Open your file in the Figma desktop app and switch to Dev Mode.') },
      { text: tr('In the panel on the right, turn on the desktop MCP server.') },
    ],
    ask: tr('Describe the frame I have selected in Figma.'),
    note: tr('Figma offers this only with a paid Dev or Full seat.'),
  },
];

/** What a card says it is: a ready-made one's own words, or what a server of the user's runs or reaches. */
export type About = { kind: 'said'; text: string } | { kind: 'program'; name: string } | { kind: 'address'; host: string };

/** The server to save. `program` is the full path that was found. */
export function readyConfig(r: ReadyServer, found: { program: string; token: string }): ServerConfig {
  const base = { name: r.name, enabled: true, tools: {}, call_secs: r.callSecs ?? 120, rule: 'ask' as const };
  if (r.kind === 'program') {
    return { ...base, transport: { kind: 'stdio', program: found.program, args: [...r.args], env: { ...r.env } } };
  }
  const token = found.token.trim();
  return { ...base, transport: { kind: 'http', url: r.url, headers: token ? { Authorization: `Bearer ${token}` } : {} } };
}

/** What may stand before the package without changing what is run. */
const QUIET = new Set(['-y', '--yes', '-q', '--quiet']);

/** A version or a tag behind a package's name: never another package or an address. */
const VERSION = /^@(?:latest|next|beta|\d+(?:\.\d+){0,3}(?:-[\w.]+)?)$/u;

/**
 * Whether a saved server is this ready-made connection: by what it runs or
 * reaches, never by its name alone. The card carries the maker's name, so a
 * program has to be started the way the maker says: by that launcher, running
 * that package or script and nothing in front of it.
 */
export function isReady(r: ReadyServer, s: ServerConfig): boolean {
  const t = s.transport;
  if (r.kind === 'address') return t.kind !== 'stdio' && t.url.startsWith(r.mark);
  if (t.kind !== 'stdio' || lastPart(t.program).replace(/\.(?:exe|cmd|bat)$/iu, '').toLowerCase() !== r.program) return false;
  // A variable or a folder of its own can change what is run.
  if (t.cwd || Object.entries(t.env).some(([k, v]) => r.env?.[k] !== v)) return false;
  // A script of the program's own: exactly that command line, however it is cased.
  if (r.launcher === null) return t.args.join('\n').toLowerCase() === r.args.join('\n').toLowerCase();
  // The package as written, with or without a version behind it.
  const run = t.args.find((a) => !QUIET.has(a)) ?? '';
  return run === r.mark || (run.startsWith(r.mark) && VERSION.test(run.slice(r.mark.length)));
}
