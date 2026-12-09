/**
 * Pacing: the shortest time between two messages Galamay types on one chat
 * site, so a fast run of results does not look to the site like a flood.
 * It holds only what Galamay types (results and other `send_text`), never
 * the user's own messages, and the instruction block goes in front of the
 * user's message as the user sends it, so it is never held either.
 */

/** The shortest time between Galamay's messages on a site when the user set none. */
export const PACING_DEFAULT_MS = 2000;
export const PACING_MAX_MS = 60_000;

/** A gap the user set, kept to whole tenths of a second between 0 and 60 s; anything else is the default. */
export function pacingMs(v: unknown): number {
  if (typeof v !== 'number' || !Number.isFinite(v)) return PACING_DEFAULT_MS;
  return Math.min(PACING_MAX_MS, Math.max(0, Math.round(v / 100) * 100));
}

/**
 * Runs each site's sends one after another, each at least the site's gap
 * after the previous one started. Sends of different sites do not wait for
 * each other. A send that is no longer wanted when its time comes is the
 * caller's to skip; it still counts as not sent, so the next one is not held
 * for it.
 */
export class Pacer {
  private readonly last = new Map<string, number>();
  private readonly queues = new Map<string, Array<() => boolean>>();
  private readonly timers = new Map<string, ReturnType<typeof setTimeout>>();

  constructor(
    private readonly gapOf: (site: string) => number,
    private readonly now: () => number = Date.now,
  ) {}

  /** Queues `send` for `site`. It returns whether it typed anything (only then does the next one wait). */
  run(site: string, send: () => boolean): void {
    const q = this.queues.get(site) ?? [];
    q.push(send);
    this.queues.set(site, q);
    this.pump(site);
  }

  /** How long the next send of `site` would wait now. */
  waitFor(site: string): number {
    const last = this.last.get(site);
    return last === undefined ? 0 : Math.max(0, last + this.gapOf(site) - this.now());
  }

  private pump(site: string): void {
    if (this.timers.has(site)) return;
    const q = this.queues.get(site);
    while (q && q.length > 0) {
      const wait = this.waitFor(site);
      if (wait > 0) {
        this.timers.set(
          site,
          setTimeout(() => {
            this.timers.delete(site);
            this.pump(site);
          }, wait),
        );
        return;
      }
      const send = q.shift();
      if (send?.()) this.last.set(site, this.now());
    }
    this.queues.delete(site);
  }
}
