/** Mounting a component in jsdom, with props a test can change afterwards. */
import { flushSync, mount, unmount, type Component } from 'svelte';

const mounted: object[] = [];

/** Puts the component in the page; the returned props are live, as a parent's would be. */
export function show<P extends Record<string, unknown>>(component: Component<P>, initial: P): P {
  const props = $state(initial);
  mounted.push(mount(component, { target: document.body, props }));
  flushSync();
  return props;
}

export function clear(): void {
  for (const m of mounted.splice(0)) void unmount(m);
  flushSync();
  document.body.replaceChildren();
}

export const all = (id: string): HTMLElement[] => [...document.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)];
export const one = (id: string): HTMLElement | null => all(id)[0] ?? null;
export const button = (id: string, index = 0): HTMLButtonElement => {
  const found = all(id)[index];
  if (!(found instanceof HTMLButtonElement)) throw new Error(`no button ${id}`);
  return found;
};
export const words = (id: string, index = 0): string => (all(id)[index]?.textContent ?? '').replace(/\s+/g, ' ').trim();
export const page = (): string => document.body.textContent.replace(/\s+/g, ' ').trim();

export function click(id: string, index = 0): void {
  button(id, index).click();
  flushSync();
}

export function send(target: EventTarget, event: Event): Event {
  target.dispatchEvent(event);
  flushSync();
  return event;
}

export const key = (type: 'keydown' | 'keyup', name: string, repeat = false): KeyboardEvent =>
  new KeyboardEvent(type, { key: name, repeat, bubbles: true, cancelable: true });
export const pointer = (type: string, which = 0): MouseEvent => new MouseEvent(type, { button: which, bubbles: true, cancelable: true });
