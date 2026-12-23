// Keeps the buttons of a list locked for a moment after they moved. A request
// answered here, or in the other place that can answer it, leaves the list and
// the next one moves up into its place; a banner above comes or goes: without
// this, the second press of a double click would answer a request that was
// never aimed at.
import { untrack } from 'svelte';
import { ARM_DELAY_MS } from './approval.ts';

/** How far a button may shift, in pixels, and still be under the pointer that was aimed at it. */
const SHIFT_PX = 4;

/** Where an element stands in the page's layout. Scrolling does not change it: that is the user's own doing. */
function place(el: HTMLElement): readonly [number, number] {
  let [x, y] = [0, 0];
  for (let e: Element | null = el; e instanceof HTMLElement; e = e.offsetParent) {
    x += e.offsetLeft;
    y += e.offsetTop;
  }
  return [x, y];
}

/** Which entries a list shows, in order, and where its buttons are. Must be made while a component starts. */
export class Stillness {
  /** The entries as they were last. */
  private last = $state<string | null>(null);
  /** The list moved less than ARM_DELAY_MS ago. */
  private waits = $state(false);
  private timer: ReturnType<typeof setTimeout> | undefined;
  private box: HTMLElement | null = null;
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- compared at a press, never drawn
  private places = new Map<Element, readonly [number, number]>();
  private readonly now = $derived.by(() => this.entries().map((e) => `${JSON.stringify(e)}\n`).join(''));
  /**
   * Entries changed their place, and the timer has not started yet: true
   * already in the draw that moves them. Entries added at the end move
   * nothing. With `fresh` every change counts, the first showing too: for a
   * list whose entries have no lock of their own.
   */
  private readonly changed = $derived.by(() => (this.last === null ? this.fresh : this.fresh ? this.now !== this.last : !this.now.startsWith(this.last)));
  /** Whether the buttons are locked: from a move until nothing moved for ARM_DELAY_MS. */
  readonly moved = $derived.by(() => this.waits || this.changed);

  constructor(
    private readonly entries: () => readonly string[],
    private readonly fresh = false,
  ) {
    $effect(() => {
      const now = this.now;
      untrack(() => {
        if (this.changed) this.lock();
        this.last = now;
      });
    });
    $effect(() => () => clearTimeout(this.timer));
  }

  private lock(): void {
    this.waits = true;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => (this.waits = false), ARM_DELAY_MS);
  }

  /** For the element that holds the buttons (`use:still.watch`): whatever moves them locks them, also something above that is not in the list. */
  readonly watch = (box: HTMLElement): { destroy(): void } | undefined => {
    this.box = box;
    this.look();
    if (typeof ResizeObserver === 'undefined') return undefined;
    // What comes or goes above the box changes the size of something around it.
    const sizes = new ResizeObserver(() => this.look());
    for (let e: Element | null = box; e !== null; e = e.parentElement) sizes.observe(e);
    return {
      destroy() {
        sizes.disconnect();
      },
    };
  };

  /** Asked at the press itself, before anything is answered: may the buttons be used? Looks where they are now, drawn or not. */
  holds(): boolean {
    this.look();
    return !this.moved;
  }

  /** The large buttons are the ones that answer; a small one, such as "Copy the path", may shift with the text beside it. */
  private look(): void {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- compared at a press, never drawn
    const places = new Map([...(this.box?.querySelectorAll<HTMLElement>('.btn') ?? [])].map((b) => [b, place(b)] as const));
    const shifted = [...places].some(([b, [x, y]]) => {
      const before = this.places.get(b);
      return before !== undefined && (Math.abs(before[0] - x) > SHIFT_PX || Math.abs(before[1] - y) > SHIFT_PX);
    });
    this.places = places;
    if (shifted) this.lock();
  }
}
