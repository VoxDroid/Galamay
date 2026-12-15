/**
 * Probes asked of a chat page and not answered yet (src/shared/probe.ts).
 * One request per `ask`; each is answered once: by the page, or, when the tab
 * has no content script, the page does not take the request or it does not
 * answer within the timeout, by the unreachable answer (not ok, no checks).
 * Timers and ids are injected so the rule can be tested.
 */
import { PROBE_TIMEOUT_MS, unreachableAnswer, type ProbeAnswer } from '../shared/probe.ts';

interface Waiter {
  tab: number;
  done: (a: ProbeAnswer) => void;
  timer: ReturnType<typeof setTimeout>;
}

export class ProbeRouter {
  private readonly waiting = new Map<string, Waiter>();

  constructor(
    /** Hands the request to the content script of `tab`; false when the tab has none or it does not take it. */
    private readonly toPage: (tab: number, rid: string) => boolean,
    private readonly newId: () => string = () => crypto.randomUUID(),
    private readonly timeoutMs: number = PROBE_TIMEOUT_MS,
  ) {}

  /** Asks the page of `tab`; `done` is called exactly once. */
  ask(tab: number, done: (a: ProbeAnswer) => void): void {
    const rid = this.newId();
    const timer = setTimeout(() => {
      if (this.waiting.delete(rid)) done(unreachableAnswer());
    }, this.timeoutMs);
    this.waiting.set(rid, { tab, done, timer });
    if (!this.toPage(tab, rid)) {
      clearTimeout(timer);
      this.waiting.delete(rid);
      done(unreachableAnswer());
    }
  }

  /** A page answered the request `rid`. Only the tab that was asked can answer it; returns whether it was taken. */
  answered(tab: number, rid: string, answer: ProbeAnswer): boolean {
    const w = this.waiting.get(rid);
    if (w === undefined || w.tab !== tab) return false;
    clearTimeout(w.timer);
    this.waiting.delete(rid);
    w.done(answer);
    return true;
  }

  /** How many requests wait for an answer. */
  get pending(): number {
    return this.waiting.size;
  }
}
