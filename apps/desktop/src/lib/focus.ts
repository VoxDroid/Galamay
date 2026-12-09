// Where the keyboard focus goes after an action, so it is never left on the
// page body. A question that closes gives the focus back to the button that
// asked it, once that button is drawn again.
import { tick } from 'svelte';

/** Focuses the element `get` finds once the page has updated. */
export function refocus(get: () => HTMLElement | null | undefined): void {
  void tick().then(() => get()?.focus());
}
