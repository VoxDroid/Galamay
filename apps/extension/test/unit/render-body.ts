/**
 * A component drawn once, as the extension draws it, and the markup it made.
 * The extension ships the browser build of its components only, so this is
 * what is tested: nothing is rendered the way a server would.
 */
import { flushSync, mount, unmount, type Component } from 'svelte';

export function render<P extends Record<string, unknown>>(component: Component<P>, options: { props: P }): { body: string } {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const instance = mount(component, { target, props: options.props });
  flushSync();
  // So that the markup says what the page shows: a box that is ticked says it,
  // and the test id stands last in its tag, after what the state sets.
  for (const el of target.querySelectorAll('*')) {
    if (el instanceof HTMLInputElement && el.checked) el.setAttribute('checked', '');
    const id = el.getAttribute('data-testid');
    if (id === null) continue;
    el.removeAttribute('data-testid');
    el.setAttribute('data-testid', id);
  }
  const written = new XMLSerializer();
  const body = Array.from(target.childNodes, (node) => written.serializeToString(node))
    .join('')
    .replaceAll(/ xmlns="[^"]*"/g, '');
  void unmount(instance);
  target.remove();
  return { body };
}
