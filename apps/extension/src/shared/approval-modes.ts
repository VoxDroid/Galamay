/**
 * Every word the extension says about the Galamay app's approval modes, in
 * one place (docs/protocol.md section 7, "Approval modes"). The desktop app
 * uses the same words; when the app's rule changes, this table changes and
 * nothing else does.
 */
import type { AllowingMode, ApprovalMode } from "./protocol.ts";

export interface ModeWords {
  /** The plain name, as the Galamay app shows it. */
  name: string;
  /** What the mode lets through without asking, in one line. */
  line: string;
}

export const MODE_WORDS: Readonly<Record<ApprovalMode, ModeWords>> = {
  manual: {
    name: "Manual",
    line: "Asks before every change and every command.",
  },
  accept_edits: {
    name: "Accept edits",
    line: "New files and folders, and copying or moving a single file without replacing one, go ahead without asking. Replacing a file goes ahead without asking until the AI has read a file's content in this task. Deleting and moving a folder always ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands always ask.",
  },
  auto: {
    name: "Auto",
    line: "Creating, copying or moving a single file, and replacing a file go ahead without asking. Deleting and moving a folder go ahead without asking until the AI has read a file's content in this task; then they ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands ask, unless one of your rules allows them.",
  },
  bypass: {
    name: "Bypass",
    line: "Nothing asks, commands included, except the clipboard and screenshots. Blocked folders stay blocked, file changes can be undone, commands cannot. Galamay goes back to Manual when it restarts.",
  },
};

/** The words of "Also allow for this task", the same in the desktop app. */
export const TASK_REMEMBER_WORDS =
  "Also allow for this task: later calls of the same tool that create a new file or folder, or copy or move a single file without replacing one, run without asking until the AI reads a file's content. Deleting, replacing a file and moving a folder still ask.";

/** What holds whatever the mode, the same in the desktop app. */
export const EVERY_MODE_WORDS =
  "In every mode, file changes happen only inside folders you granted and can still be undone. Commands run only in folders where you turned them on, are not limited to your granted folders, and cannot be undone.";

/** A card whose call the approval mode let go ahead without asking. */
export function allowedByModeText(mode: AllowingMode): string {
  return `Allowed without asking: the approval mode is ${MODE_WORDS[mode].name}.`;
}

/** The warning that stands while a mode lets much through, or null. */
export function modeWarning(
  mode: ApprovalMode,
): { level: "bypass" | "auto"; lead: string; text: string } | null {
  if (mode === "bypass") {
    return {
      level: "bypass",
      lead: "Bypass is on.",
      text: "Every change to your files, deleting included, goes ahead without asking you. Choose Manual below to be asked again.",
    };
  }
  if (mode === "auto")
    return {
      level: "auto",
      lead: "Auto is on:",
      text: "most changes go ahead without asking you.",
    };
  return null;
}
