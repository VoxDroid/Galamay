/**
 * Keeps the keyboard focus on the page. A control that goes away with the
 * focus on it, or is switched off while its action runs, leaves the focus on
 * the body, and the next Tab would start at the top of the window. Here it
 * comes back to the control once that can be used again, or goes to the
 * page's heading when the control is gone. What a screen does by itself
 * (`refocus`) comes first.
 */

/** Longer than a screen's own refocus takes. */
export const KEEP_FOCUS_MS = 40;

const usable = (e: HTMLElement): boolean => e.isConnected && !e.matches(':disabled');

/** Watches `root` until the function it returns is called. */
export function keepFocus(root: HTMLElement): () => void {
  let last: HTMLElement | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const look = (): void => {
    if (last === null || document.activeElement !== document.body) return;
    if (usable(last)) {
      last.focus({ preventScroll: true });
    } else if (!last.isConnected) {
      const heading = root.querySelector<HTMLElement>('main h1');
      last = null;
      heading?.setAttribute('tabindex', '-1');
      heading?.focus({ preventScroll: true });
    }
  };
  const came = (e: FocusEvent): void => {
    last = e.target as HTMLElement;
  };
  // Pressed beside every control: the focus is meant to go.
  const left = (e: FocusEvent): void => {
    const from = e.target as HTMLElement;
    if (e.relatedTarget === null && document.hasFocus() && usable(from)) last = null;
  };
  const changes = new MutationObserver(() => {
    clearTimeout(timer);
    timer = setTimeout(look, KEEP_FOCUS_MS);
  });
  root.addEventListener('focusin', came);
  root.addEventListener('focusout', left);
  changes.observe(root, { childList: true, subtree: true, attributes: true, attributeFilter: ['disabled'] });
  return () => {
    clearTimeout(timer);
    changes.disconnect();
    root.removeEventListener('focusin', came);
    root.removeEventListener('focusout', left);
  };
}
