/**
 * Which model name of the page counts (`ProviderSpec.model`). A name counts
 * once it has held for `MODEL_HOLD_MS`, and not before `MODEL_SETTLE_MS`
 * after the page loaded or showed another conversation: a page still loading
 * may show the site's usual model first. A page that shows no name keeps the
 * last one. Galamay only reads the name, it never changes the model.
 */

/** How long after a page loads or changes its conversation a name starts to count. */
export const MODEL_SETTLE_MS = 5000;

/** How long a name must stay the same before it counts. */
export const MODEL_HOLD_MS = 1500;

export class ModelWatch {
  /** The name that counts now; null before the first. */
  private name: string | null = null;
  private seen: string | null = null;
  private since = 0;
  private from: number;

  constructor(now: number) {
    this.from = now;
  }

  /** One look at the name the page shows (`''`: none) at time `now` (ms). Returns the name that counts, or null. */
  look(name: string, now: number): string | null {
    if (name === '' || name === this.name) {
      this.seen = null;
      return this.name;
    }
    if (name !== this.seen) {
      this.seen = name;
      this.since = now;
    }
    if (now - this.from >= MODEL_SETTLE_MS && now - this.since >= MODEL_HOLD_MS) {
      this.name = name;
      this.seen = null;
    }
    return this.name;
  }

  /** The page shows another conversation: its name is read anew. */
  reset(now: number): void {
    this.name = null;
    this.seen = null;
    this.from = now;
  }
}
