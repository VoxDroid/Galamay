// The words for the access level of a chat and for plan mode (protocol
// section 7, "Access level per chat" and "Plan mode"). The levels come from
// the engine; only the words are here.

import type { AccessLevel } from './types.ts';

export interface LevelWords {
  value: AccessLevel;
  label: string;
  detail: string;
}

/** Every level, the strictest first. */
export const ACCESS_LEVELS: readonly LevelWords[] = [
  { value: 'read_only', label: 'Read only', detail: 'Only tools that change nothing run: reading, listing, searching.' },
  {
    value: 'read_write',
    label: 'Read and write',
    detail: 'File changes in granted folders can be asked for. No commands, no processes, no tool servers.',
  },
  { value: 'full', label: 'Full', detail: 'Everything your folders, commands and approval mode allow.' },
];

/** The name of a level. */
export function accessLabel(level: AccessLevel): string {
  return ACCESS_LEVELS.find((l) => l.value === level)?.label ?? 'Full';
}

/** Most characters of the note sent back with a plan that was not approved. */
export const PLAN_NOTE_MAX = 1000;

export const ACCESS_WORDS = {
  legend: 'Access and result size',
  defaultLabel: 'New chats start with',
  defaultHelp:
    'A chat can be given its own level under Chats on the Status screen. Where a level and the approval mode differ, the stricter one holds. Only you can change a level, here.',
  sitesLead: 'The most characters of one result Galamay types into a chat of each site. A longer result is read in parts.',
  noEngine: 'These can be changed while Galamay runs.',
  chatsHeading: 'Chats',
  chatsLead:
    'What the AI may do in each chat. Plan mode lets only tools that read run, until you approve a plan the AI sends.',
  planLabel: 'Plan mode',
  planOn: 'Only tools that read run. The AI sends a plan and waits for you.',
  plansHeading: 'Plans waiting for you',
} as const;
