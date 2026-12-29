/**
 * Every word the extension says about the Galamay app's approval modes, in
 * one place (docs/protocol.md section 7, "Approval modes"). The desktop app
 * uses the same words; when the app's rule changes, this table changes and
 * nothing else does.
 */
import type { AllowingMode, ApprovalMode } from "./protocol.ts";
import { tr, trKey, trMark, type Key } from "../generated/i18n/tr.ts";

export interface ModeWords {
  /** The plain name, as the Galamay app shows it. */
  name: Key;
  /** What the mode lets through without asking, in one line. */
  line: Key;
}

export const MODE_WORDS: Readonly<Record<ApprovalMode, ModeWords>> = {
  manual: {
    name: trMark("Manual"),
    line: trMark("Asks before every change and every command."),
  },
  accept_edits: {
    name: trMark("Accept edits"),
    line: trMark("New files and folders, and copying or moving a single file without replacing one, go ahead without asking. Replacing a file goes ahead without asking until the AI has read a file's content in this task. Deleting and moving a folder always ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands always ask."),
  },
  auto: {
    name: trMark("Auto"),
    line: trMark("Creating, copying or moving a single file, and replacing a file go ahead without asking. Deleting and moving a folder go ahead without asking until the AI has read a file's content in this task; then they ask. After the AI has read a file's content, changes in places where programs run files by themselves (such as .git, .vscode, build and test configuration, scripts) ask too. Commands ask, unless one of your rules allows them."),
  },
  bypass: {
    name: trMark("Bypass"),
    line: trMark("Changes and commands run without asking. The clipboard, screenshots and commands that wipe a disk or delete a drive, your home folder or a system folder still ask. Blocked folders stay blocked, file changes can be undone, commands cannot."),
  },
};

/** The words of "Also allow for this task", the same in the desktop app. */
export const TASK_REMEMBER_WORDS = trMark(
  "Also allow for this task: later calls of the same tool that create a new file or folder, or copy or move a single file without replacing one, run without asking until the AI reads a file's content. Deleting, replacing a file and moving a folder still ask.",
);

/** What holds whatever the mode, the same in the desktop app. */
export const EVERY_MODE_WORDS = trMark(
  "In every mode, file changes happen only inside folders you granted and can still be undone. Commands run only in folders that allow them, are not limited to your granted folders, and cannot be undone.",
);

/** A card whose call the approval mode let go ahead without asking. In the user's language: drawn only. */
export function allowedByModeText(mode: AllowingMode): string {
  return tr("Allowed without asking: the approval mode is {mode}.", { mode: trKey(MODE_WORDS[mode].name) });
}
