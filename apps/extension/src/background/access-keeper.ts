/**
 * Gives back what "Attach a page" asked for when no side panel is left to do
 * it (src/shared/page-access.ts): when a panel disconnects, when a grant comes
 * after its panel closed, when the worker starts and when the browser starts.
 * Only side panels claim entries; the other pages of the extension (pairing)
 * claim nothing, so their being open keeps nothing.
 */
import { sweepAccess, type AccessApi } from '../shared/page-access.ts';

/** A panel reconnects within this long after the worker starts, and claims what it has open. */
export const START_WAIT_MS = 5_000;
/** A claim sent with a question reaches the worker before the grant is looked at. */
export const GRANT_WAIT_MS = 2_000;

export class AccessKeeper {
  private readonly panels = new Map<object, Set<string>>();
  private last: Promise<unknown> = Promise.resolve();

  constructor(private readonly api: AccessApi) {}

  /** A panel says it has an entry open, or no longer. */
  claim(panel: object, id: string, open: boolean): void {
    const ids = this.panels.get(panel) ?? new Set<string>();
    if (open) ids.add(id);
    else ids.delete(id);
    this.panels.set(panel, ids);
  }

  /** The panel is gone. */
  left(panel: object): Promise<void> {
    return this.panels.delete(panel) ? this.sweep() : Promise.resolve();
  }

  /** One sweep at a time: what no panel claims is ended. */
  sweep(restarted = false): Promise<void> {
    const claimed = (): ReadonlySet<string> => new Set([...this.panels.values()].flatMap((s) => [...s]));
    const run = this.last.then(() => sweepAccess(this.api, claimed, restarted));
    this.last = run.catch(() => undefined);
    return this.last.then(() => undefined);
  }

  /** The worker started: panels that are open get a moment to say what they hold. */
  started(): void {
    setTimeout(() => void this.sweep(), START_WAIT_MS);
  }

  /** Something was allowed: if its panel is gone, it is taken back. */
  granted(): void {
    setTimeout(() => void this.sweep(), GRANT_WAIT_MS);
  }
}
