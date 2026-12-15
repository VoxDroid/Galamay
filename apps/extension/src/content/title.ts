/**
 * Watches the page's title for the conversation's title: a title is told
 * only once it has held still for `TITLE_HOLD_MS`, and only when it differs
 * from the one told last. The page is looked at often (`TITLE_LOOK_MS`), and
 * each look only notes how long the same title has been there: a look never
 * starts the wait again for a title it has already seen.
 */

/** How long a title must stay the same before it is told. */
export const TITLE_HOLD_MS = 1500;

/** How often the page's title is looked at. */
export const TITLE_LOOK_MS = 500;

export class TitleWatch {
  /** The title told last; null: none yet (the next one held is told, even an empty one). */
  private told: string | null = null;
  /** The title seen now that is not told yet, and when it was first seen. */
  private seen: string | null = null;
  private since = 0;

  /** One look at the title `title` at time `now` (ms). Returns the title to tell now, or null. */
  look(title: string, now: number): string | null {
    if (title === this.told) {
      this.seen = null;
      return null;
    }
    if (title !== this.seen) {
      this.seen = title;
      this.since = now;
      return null;
    }
    if (now - this.since < TITLE_HOLD_MS) return null;
    this.told = title;
    this.seen = null;
    return title;
  }

  /**
   * The page shows another conversation, or the background may have lost
   * what it was told: the title now on the page is told again once it holds.
   */
  reset(): void {
    this.told = null;
    this.seen = null;
  }
}
