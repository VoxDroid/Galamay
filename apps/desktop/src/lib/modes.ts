// The engine's approval modes (protocol section 7, "Approval modes"): what
// each lets run without asking, in the engine's final wording. Only calls
// that would ask are affected; a blocked call stays blocked.

import { say, tr } from '../generated/i18n/tr.ts';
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
  { value: 'manual', label: tr('Manual'), short: tr('Asks before every change and every command.'), does: tr('Asks before every change and every command.') },
  {
    value: 'accept_edits',
    label: tr('Accept edits'),
    short: tr('Most new, copied, moved and replaced files go ahead. Deleting, moving a folder and commands always ask.'),
    does:
      tr("New files and folders, and copying or moving a single file without replacing one, go ahead without asking. Replacing a file goes ahead without asking until the AI has read a file's content in this task. Deleting and moving a folder always ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands always ask."),
  },
  {
    value: 'auto',
    label: tr('Auto'),
    short: tr('Most file changes go ahead, deleting included. Commands ask, unless one of your rules allows them.'),
    does:
      tr("Creating, copying or moving a single file, and replacing a file go ahead without asking. Deleting and moving a folder go ahead without asking until the AI has read a file's content in this task; then they ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands ask, unless one of your rules allows them."),
  },
  {
    value: 'bypass',
    label: tr('Bypass'),
    short: tr('Nothing asks, commands included, except the clipboard and screenshots. Ends when Galamay quits.'),
    does:
      tr('Nothing asks, commands included, except the clipboard and screenshots. Blocked folders stay blocked, file changes can be undone, commands cannot. Galamay goes back to Manual when it restarts.'),
  },
];

/**
 * What holds in every mode. The engine's sentence said "everything can
 * still be undone", which commands made untrue; this says what holds.
 */
export const EVERY_MODE =
  tr('In every mode, file changes happen only inside folders you granted and can still be undone. Commands run only in folders where you turned them on, are not limited to your granted folders, and cannot be undone.');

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
 * Whether going from one mode to another asks first: a raise to Auto or
 * Bypass always, and a raise to Accept edits while changes wait for an
 * answer, since some of them may then run at once.
 */
export function asksFirst(from: ApprovalMode, to: ApprovalMode, waiting: number): boolean {
  if (rank(to) <= rank(from)) return false;
  return rank(to) >= rank('auto') || waiting > 0;
}
