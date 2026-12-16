// Ready-made tool servers: for programs people often connect, what to start
// or which address to use, and the steps on the other side. Each command is
// the one its maker gives. Nothing here is started or saved until the user
// confirms it on the Tool servers page, as for a server typed by hand.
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
  elsewhere: { text: "Get it from nodejs.org, or with your system's package manager." },
};

export interface Step {
  text: string;
  /** A command for a terminal, shown with Copy. */
  command?: string;
}

interface Common {
  /** The server's name in Galamay, which the AI sees. */
  name: string;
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
    title: 'Blender',
    detail: 'Build and change the scene you have open.',
    maker: 'MCP for Blender, a community project',
    launcher: UVX,
    program: 'uvx',
    args: ['mcp-for-blender'],
    env: { DISABLE_TELEMETRY: 'true' },
    callSecs: 300,
    steps: [
      { text: 'Open a terminal and run this. It puts an add-on into Blender.', command: 'uvx mcp-for-blender install-addon' },
      { text: 'In Blender, open Edit, Preferences, Add-ons, search for "MCP for Blender" and tick it. If it is not there, restart Blender.' },
      { text: 'Move the mouse over the 3D view, press N, open the "MCP for Blender" tab and press its start button. Do this each time you open Blender.' },
    ],
    ask: 'Look at my Blender scene, then add a simple wooden table with four chairs.',
    note: 'It can run any Python code in Blender, so save your scene first.',
  },
  {
    kind: 'program',
    name: 'roblox',
    title: 'Roblox Studio',
    detail: 'Read and change the place you have open.',
    maker: 'Roblox',
    launcher: null,
    windowsOnly: true,
    program: 'cmd',
    args: ['/c', '%LOCALAPPDATA%\\Roblox\\mcp.bat'],
    steps: [
      { text: 'Open your place in Roblox Studio, then open Assistant.' },
      { text: "In Assistant's settings, under MCP Servers, turn on \"Enable Studio as MCP server\"." },
    ],
    ask: 'List what is in the Workspace of my open Roblox place.',
  },
  {
    kind: 'program',
    name: 'browser',
    title: 'A web browser',
    detail: 'Open pages, click and fill in forms in a browser window of its own.',
    maker: 'Playwright, by Microsoft',
    launcher: NPX,
    program: 'npx',
    args: ['-y', '@playwright/mcp@latest'],
    steps: [],
    ask: 'Open example.com in the browser and tell me what the page says.',
    note: 'It is not your own browser window. If you sign in to a site there, the AI can use that account.',
  },
  {
    kind: 'program',
    name: 'chrome',
    title: 'Chrome DevTools',
    detail: 'Find out why a web page you are building is slow or broken.',
    maker: 'Google',
    launcher: NPX,
    program: 'npx',
    args: ['-y', 'chrome-devtools-mcp@latest', '--no-usage-statistics'],
    steps: [{ text: 'Have Google Chrome installed. A Chrome window of its own opens when the AI first uses it.' }],
    ask: 'Open http://localhost:3000 in Chrome and tell me which errors the console shows.',
  },
  {
    kind: 'program',
    name: 'documents',
    title: 'Documents to text',
    detail: 'Read PDF, Word, Excel and PowerPoint files.',
    maker: 'MarkItDown, by Microsoft',
    launcher: UVX,
    program: 'uvx',
    args: ['markitdown-mcp'],
    steps: [],
    ask: 'Read the PDF in my folder and give me a summary.',
    note: 'It can read any file you can, not only those in your granted folders, so look at the path in each question.',
  },
  {
    kind: 'address',
    name: 'context7',
    title: 'Programming guides',
    detail: 'Look up the current documentation of code libraries.',
    maker: 'Context7, by Upstash',
    url: 'https://mcp.context7.com/mcp',
    token: { label: 'API key (optional, for more use)', needed: false },
    steps: [],
    ask: 'Look up how to make a button in Svelte 5.',
  },
  {
    kind: 'address',
    name: 'github',
    title: 'GitHub',
    detail: 'Read and change your repositories, issues and pull requests.',
    maker: 'GitHub',
    url: 'https://api.githubcopilot.com/mcp/',
    token: { label: 'Access token', needed: true },
    steps: [
      { text: 'On github.com, open Settings, Developer settings, Personal access tokens, Fine-grained tokens, and make a token. Give it only the repositories and rights the AI should have.' },
    ],
    ask: 'List the open issues of my newest GitHub repository.',
  },
  {
    kind: 'address',
    name: 'figma',
    title: 'Figma',
    detail: 'Read the design you have selected in the Figma desktop app.',
    maker: 'Figma',
    url: 'http://127.0.0.1:3845/mcp',
    steps: [
      { text: 'Open your file in the Figma desktop app and switch to Dev Mode.' },
      { text: 'In the panel on the right, turn on the desktop MCP server.' },
    ],
    ask: 'Describe the frame I have selected in Figma.',
    note: 'Figma offers this only with a paid Dev or Full seat.',
  },
];

/** The server to save. `program` is the full path that was found. */
export function readyConfig(r: ReadyServer, found: { program: string; token: string }): ServerConfig {
  const base = { name: r.name, enabled: true, tools: {}, call_secs: r.callSecs ?? 120, rule: 'ask' as const };
  if (r.kind === 'program') {
    return { ...base, transport: { kind: 'stdio', program: found.program, args: [...r.args], env: { ...r.env } } };
  }
  const token = found.token.trim();
  return { ...base, transport: { kind: 'http', url: r.url, headers: token ? { Authorization: `Bearer ${token}` } : {} } };
}
