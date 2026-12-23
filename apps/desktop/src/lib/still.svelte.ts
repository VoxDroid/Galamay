// Keeps the buttons of a list locked for a moment after its entries moved. A
// request answered here, or in the other place that can answer it, leaves the
// list, and the next one moves up into its place: without this, the second
// press of a double click would answer a request that was never aimed at.
import { ARM_DELAY_MS } from './approval.ts';

/** Which entries a list shows, in order. Must be made while a component starts. */
export class Stillness {
  /** The entries as they stood when the list last held still. */
  private held = $state<string | null>(null);
  private readonly now = $derived.by(() => this.entries().map((e) => `${JSON.stringify(e)}\n`).join(''));
  /**
   * True from the moment an entry changed its place until the list has held
   * still for ARM_DELAY_MS. Entries added at the end move nothing. With
   * `fresh` every change counts, the first showing too: for a list whose
   * entries have no lock of their own.
   */
  readonly moved = $derived.by(() => (this.held === null ? this.fresh : this.fresh ? this.now !== this.held : !this.now.startsWith(this.held)));

  constructor(
    private readonly entries: () => readonly string[],
    private readonly fresh = false,
  ) {
    $effect(() => {
      const now = this.now;
      if (!this.moved) {
        this.held = now;
        return;
      }
      const timer = setTimeout(() => (this.held = now), ARM_DELAY_MS);
      return () => clearTimeout(timer);
    });
  }
}
