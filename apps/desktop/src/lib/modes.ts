// The engine's approval modes (protocol section 7, "Approval modes"): what
// each lets run without asking, in the engine's final wording. Only calls
// that would ask are affected; a blocked call stays blocked.

import type { AllowedBy, ApprovalMode } from './types.ts';

export interface ModeInfo {
  value: ApprovalMode;
  label: string;
  /** What it lets run without asking, in one line. */
  does: string;
}

export const MODES: readonly ModeInfo[] = [
  { value: 'manual', label: 'Manual', does: 'Asks before every change.' },
  {
    value: 'accept_edits',
    label: 'Accept edits',
    does:
      "New files and folders, and copying or moving a single file without replacing one, go ahead without asking. Replacing a file goes ahead without asking until the AI has read a file's content in this task. Deleting and moving a folder always ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too.",
  },
  {
    value: 'auto',
    label: 'Auto',
    does:
      "Creating, copying or moving a single file, and replacing a file go ahead without asking. Deleting and moving a folder go ahead without asking until the AI has read a file's content in this task; then they ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too.",
  },
  {
    value: 'bypass',
    label: 'Bypass',
    does: 'Nothing asks. Blocked folders stay blocked and every change can be undone. Galamay goes back to Manual when it restarts.',
  },
];

/** What holds in every mode. */
export const EVERY_MODE = 'In every mode, changes happen only inside folders you granted, and everything can still be undone.';

/** Who let a change run, in plain words; null when the journal does not say. */
export function allowedByText(a: AllowedBy | null | undefined): string | null {
  if (!a) return null;
  switch (a.by) {
    case 'user':
      return 'You allowed this';
    case 'user_for_task':
      return 'You allowed this for the task';
    case 'remembered':
      return 'Allowed for the task earlier';
    case 'mode': {
      const m = MODES.find((x) => x.value === a.mode);
      return `Allowed without asking: ${m ? m.label : a.mode}`;
    }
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
