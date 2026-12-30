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
    line: trMark("Asks before every change and command."),
  },
  accept_edits: {
    name: trMark("Accept edits"),
    line: trMark("Most new and replaced files go ahead. Deleting and commands ask."),
  },
  auto: {
    name: trMark("Auto"),
    line: trMark("Most file changes go ahead, deleting too. Commands ask unless a rule allows them."),
  },
  bypass: {
    name: trMark("Bypass"),
    line: trMark("Nothing asks, except the clipboard, screenshots and commands that would wipe a disk or your home folder."),
  },
};

/** The words of the box that remembers a yes for the task, the same in the desktop app. */
export const TASK_REMEMBER_WORDS = trMark("Don't ask again for this kind of change in this task, until the AI reads a file");

/** What holds whatever the mode, the same in the desktop app. */
export const EVERY_MODE_WORDS = trMark("Blocked places stay blocked. File changes stay in your folders and can be undone. Commands need a folder with commands on, can reach the whole computer and cannot be undone.");

/** A card whose call the approval mode let go ahead without asking. In the user's language: drawn only. */
export function allowedByModeText(mode: AllowingMode): string {
  return tr("Allowed without asking: the approval mode is {mode}.", { mode: trKey(MODE_WORDS[mode].name) });
}
