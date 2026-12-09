// Copying from the side panel. The panel's own web clipboard is used
// (navigator.clipboard.writeText, answering a click or a key press), so no
// extension permission is needed, and the panel can only write the
// clipboard, never read it. What is copied is never logged or stored.

/** How long "Copied" stays next to the button. */
export const COPIED_SHOWN_MS = 2000;

/** Puts `text` on the clipboard. Returns whether that worked. */
export async function copyText(text: string, clip: Pick<Clipboard, 'writeText'> | undefined = clipboard()): Promise<boolean> {
  if (clip === undefined) return false;
  try {
    await clip.writeText(text);
    return true;
  } catch {
    return false;
  }
}

/** The browser's clipboard, where there is one (not in the tests' server render). */
function clipboard(): Pick<Clipboard, 'writeText'> | undefined {
  const nav = (globalThis as { navigator?: { clipboard?: Clipboard } }).navigator;
  return nav?.clipboard;
}
