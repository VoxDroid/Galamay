// Copying to the system clipboard. The window's own web clipboard is used
// (navigator.clipboard.writeText, answering a click or a key press), so no
// Tauri permission and no plugin is needed, and the page can only write the
// clipboard, never read it. What is copied is never logged: a pairing code is
// copied too.

/** How long "Copied" stays next to the button. */
export const COPIED_SHOWN_MS = 2000;

/** Puts `text` on the clipboard. Returns whether that worked. */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}
