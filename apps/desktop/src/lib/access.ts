// The words for the access level of a chat and for plan mode (protocol
// section 7, "Access level per chat" and "Plan mode"). The levels come from
// the engine; only the words are here.

import { tr } from '../generated/i18n/tr.ts';
import type { AccessLevel, ToolGroup } from './types.ts';

export interface LevelWords {
  value: AccessLevel;
  label: string;
  detail: string;
}

/** Every level, the strictest first. */
export const ACCESS_LEVELS: readonly LevelWords[] = [
  { value: 'read_only', label: tr('Read only'), detail: tr('Only tools that change nothing run: reading, listing, searching.') },
  {
    value: 'read_write',
    label: tr('Read and write'),
    detail: tr('File changes in granted folders can be asked for. No commands, no processes, no tool servers.'),
  },
  { value: 'full', label: tr('Full'), detail: tr('Everything your folders, commands and approval mode allow.') },
];

export interface GroupWords {
  value: ToolGroup;
  label: string;
  detail: string;
}

/** The groups of tools that can be off in a chat, in the engine's order. */
export const TOOL_GROUPS: readonly GroupWords[] = [
  { value: 'commands', label: tr('Commands'), detail: tr('Programs, terminals and what they print') },
  { value: 'git', label: 'Git', detail: tr('Status, changes, history, commits and worktrees') },
  { value: 'web', label: tr('Web'), detail: tr('Fetching pages and web requests') },
  { value: 'servers', label: tr('Tool servers'), detail: tr('Every tool of the servers you connected') },
  { value: 'computer', label: tr('This computer'), detail: tr('System information, clipboard and screen') },
  { value: 'databases', label: tr('Databases'), detail: tr('Reading SQLite files') },
];

/** How many groups are off, in words: the closed picker's line. */
export function toolsLine(off: readonly ToolGroup[]): string {
  const names = TOOL_GROUPS.filter((g) => off.includes(g.value)).map((g) => g.label);
  return names.length === 0 ? tr('Tools: all on') : tr('Tools off: {names}', { names: names.join(', ') });
}

/** The name of a level. */
export function accessLabel(level: AccessLevel): string {
  return ACCESS_LEVELS.find((l) => l.value === level)?.label ?? tr('Full');
}

/** Most characters of the note sent back with a plan that was not approved. */
export const PLAN_NOTE_MAX = 1000;

export const ACCESS_WORDS = {
  legend: tr('Access and result size'),
  defaultLabel: tr('New chats start with'),
  defaultHelp:
    tr('A chat can be given its own level under Chats on Home. Where a level and the approval mode differ, the stricter one holds. Only you can change a level, here.'),
  sitesLead: tr('The most characters of one result Galamay types into a chat of each site. A longer result is read in parts.'),
  noEngine: tr('These can be changed while Galamay runs.'),
  chatsHeading: tr('Chats'),
  chatsLead:
    tr('What the AI may do in each chat. Plan mode lets only tools that read run, until you approve a plan the AI sends.'),
  planLabel: tr('Plan mode'),
  planOn: tr('Only tools that read run. The AI sends a plan and waits for you.'),
  toolsHelp: tr('What you switch off here the AI cannot use in this chat. A tool that is on still follows the access level, the approval mode and your settings.'),
  plansHeading: tr('Plans waiting for you'),
} as const;
