/**
 * Pacing: the shortest time between two messages Galamay types on one chat
 * site, so a fast run of results does not look to the site like a flood.
 * It holds only what Galamay types (results and other `send_text`), never
 * the user's own messages, and the instruction block goes in front of the
 * user's message as the user sends it, so it is never held either.
 */

/** The shortest time between Galamay's messages on a site when the user set none and the site has no default of its own. */
export const PACING_DEFAULT_MS = 2000;
export const PACING_MAX_MS = 60_000;

/**
 * Defaults of sites that refused fast sends in live tests (2026-12-15): DeepSeek answered "Messages too
 * frequent" after about ten results sent seconds apart, Kimi showed a "too many people" dialog after twenty
 * and T3 Chat a bot check after six. These are first guesses, to be tuned (docs/providers.md, "Pacing").
 * A site that is not here uses `PACING_DEFAULT_MS`; the user can change each one.
 */
export const PACING_SITE_DEFAULTS: Readonly<Record<string, number>> = { deepseek: 4000, kimi: 4000, t3chat: 4000 };

/** How much longer than its gap a message may be held, as a fraction of the gap, so the sends do not come at a fixed rhythm. */
export const PACING_SPREAD = 0.25;

/** The gap a site has when the user set none. */
export function pacingDefaultMs(site: string): number {
  return Object.hasOwn(PACING_SITE_DEFAULTS, site) ? (PACING_SITE_DEFAULTS[site] ?? PACING_DEFAULT_MS) : PACING_DEFAULT_MS;
}

/** The gap in force on a site: what the user set (`set`), or the site's default when nothing is set. */
export function pacingFor(site: string, set: unknown): number {
  return set === undefined ? pacingDefaultMs(site) : pacingMs(set);
}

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
  /** Each site's extra hold after its last send, as a fraction of its gap (0 up to `spread`). */
  private readonly extra = new Map<string, number>();

  /**
   * `spread` is the most a message is held beyond the gap, as a fraction of it: the gap is a shortest time,
   * so the hold is never shorter. One random draw per send keeps the wait stable while it is counted down.
   */
  constructor(
    private readonly gapOf: (site: string) => number,
    private readonly now: () => number = Date.now,
    private readonly spread = 0,
    private readonly random: () => number = Math.random,
  ) {}

  /** Queues `send` for `site`. It returns whether it typed anything (only then does the next one wait). */
  run(site: string, send: () => boolean): void {
    const q = this.queues.get(site) ?? [];
    q.push(send);
    this.queues.set(site, q);
    this.pump(site);
  }

  /** Whether a send of `site` queued now would go at once: none waits before it, and the gap has passed. */
  idle(site: string): boolean {
    return !this.timers.has(site) && !this.queues.has(site) && this.waitFor(site) === 0;
  }

  /** How long the next send of `site` would wait now. */
  waitFor(site: string): number {
    const last = this.last.get(site);
    if (last === undefined) return 0;
    const gap = this.gapOf(site);
    return Math.max(0, last + Math.round(gap * (1 + (this.extra.get(site) ?? 0))) - this.now());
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
      if (send?.()) {
        this.last.set(site, this.now());
        this.extra.set(site, this.spread * this.random());
      }
    }
    this.queues.delete(site);
  }
}
