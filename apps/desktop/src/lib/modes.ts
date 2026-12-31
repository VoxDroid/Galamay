// The engine's approval modes (protocol section 7, "Approval modes"): what
// each lets run without asking, in the engine's final wording. Only calls
// that would ask are affected; a blocked call stays blocked.

import { say, tr } from '../generated/i18n/tr.ts';
import type { AppState } from './state.svelte.ts';
import type { AllowedBy, ApprovalMode } from './types.ts';

export interface ModeInfo {
  value: ApprovalMode;
  label: string;
  /** The short of it, for the list of modes. */
  short: string;
  /** What it lets run without asking, exactly. */
  does: string;
}

export const MODES: readonly ModeInfo[] = [
  { value: 'manual', label: tr('Manual'), short: tr('Asks before every change and command.'), does: tr('Asks before every change and every command.') },
  {
    value: 'accept_edits',
    label: tr('Accept edits'),
    short: tr('Most new and replaced files go ahead. Deleting and commands ask.'),
    does:
      tr("New files and folders, and copying or moving a single file without replacing one, go ahead without asking. Replacing a file goes ahead without asking until the AI has read a file's content in this task. Deleting and moving a folder always ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands always ask."),
  },
  {
    value: 'auto',
    label: tr('Auto'),
    short: tr('Most file changes go ahead, deleting too. Commands ask unless a rule allows them.'),
    does:
      tr("Creating, copying or moving a single file, and replacing a file go ahead without asking. Deleting and moving a folder go ahead without asking until the AI has read a file's content in this task; then they ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands ask, unless one of your rules allows them."),
  },
  {
    value: 'bypass',
    label: tr('Bypass'),
    short: tr('Nothing asks, except the clipboard, screenshots and commands that would wipe a disk or your home folder.'),
    does:
      tr('Nothing asks, commands included, except the clipboard, screenshots and commands that would wipe a disk or your home folder. A chat Galamay has written into by itself, and a program that connects to Galamay, count as Auto.'),
  },
];

/** What holds in every mode. */
export const EVERY_MODE =
  tr('Blocked places stay blocked. File changes stay in your folders and can be undone. Commands need a folder with commands on, can reach the whole computer and cannot be undone.');

/** The very short list that asks whatever the mode. The check of commands reads their text, so it is a brake only. */
export const ALWAYS_ASKS: readonly string[] = [
  tr('Reading or replacing the clipboard, and pictures of the screen.'),
  tr('Commands that would wipe a disk, destroy backups or boot data, or delete your home folder or a whole drive. This catches the plain cases, not every one.'),
];

/** Who let a change run, in plain words; null when the journal does not say. */
export function allowedByText(a: AllowedBy | null | undefined): string | null {
  if (!a) return null;
  switch (a.by) {
    case 'user':
      return tr('You allowed this');
    case 'user_for_task':
      return tr('You allowed this for the task');
    case 'remembered':
      return tr('Allowed for the task earlier');
    case 'mode': {
      const m = MODES.find((x) => x.value === a.mode);
      return tr('Allowed without asking: {mode}', { mode: m ? m.label : a.mode });
    }
    case 'rule':
      return tr('Allowed without asking: Auto mode, by your rule {rule} ({text})', { rule: a.rule, text: say(a.text) });
  }
}

export function modeInfo(mode: ApprovalMode): ModeInfo {
  return MODES.find((m) => m.value === mode) ?? (MODES[0] as ModeInfo);
}

function rank(mode: ApprovalMode): number {
  return MODES.findIndex((m) => m.value === mode);
}

/**
 * Whether going from one mode to another asks first: only a raise that lets
 * waiting changes run. `wouldRun` is how many it lets run, null when the
 * engine could not say.
 */
export function asksFirst(from: ApprovalMode, to: ApprovalMode, wouldRun: number | null): boolean {
  return rank(to) > rank(from) && wouldRun !== 0;
}

/** `asksFirst` as things stand: the engine is asked only where something waits. */
export async function raiseAsks(app: AppState, from: ApprovalMode, to: ApprovalMode): Promise<boolean> {
  const counted = rank(to) > rank(from) && app.waitingCount > 0;
  return asksFirst(from, to, counted ? await app.modeWouldRun(to) : 0);
}
