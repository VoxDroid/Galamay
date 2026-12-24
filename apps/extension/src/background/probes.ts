/**
 * Probes asked of a chat page and not answered yet (src/shared/probe.ts).
 * One request per `ask`; each is answered once: by the page, or, when the tab
 * has no content script, the page does not take the request or it does not
 * answer within the timeout, by the unreachable answer (not ok, no checks).
 * Timers and ids are injected so the rule can be tested.
 */
import { keepNewest } from '../shared/keep-newest.ts';
import { PROBE_TIMEOUT_MS, unreachableAnswer, type ProbeAnswer } from '../shared/probe.ts';
import { Trace } from '../content/trace.ts';
import type { ProbeTraceEntry } from '../shared/protocol.ts';

/** The most entries the background keeps of its own handling in one tab. */
export const BG_TRACE_MAX = 100;
/** The most tabs the background keeps a trace for. */
const BG_TRACE_TABS_MAX = 50;

/**
 * What the background did with a tab's messages, as short fixed lines (the
 * same rule as the page's trace: fixed words, numbers and short ids only,
 * never page content), a small ring per tab. In memory only.
 */
export class TabTraces {
  private readonly rings = new Map<number, Trace>();

  /** Adds a line to the tab's ring. */
  add(tab: number, text: string): void {
    let ring = this.rings.get(tab);
    if (ring === undefined) {
      ring = new Trace(BG_TRACE_MAX);
      this.rings.set(tab, ring);
      // Tabs come and go: the oldest tab's ring is let go first.
      keepNewest(this.rings, BG_TRACE_TABS_MAX);
    }
    ring.add(text);
  }

  /** The tab's entries, oldest first. */
  list(tab: number): ProbeTraceEntry[] {
    return this.rings.get(tab)?.list() ?? [];
  }

  /** The tab is closed: nothing more is kept for it. */
  forget(tab: number): void {
    this.rings.delete(tab);
  }
}

interface Waiter {
  tab: number;
  done: (a: ProbeAnswer) => void;
  timer: ReturnType<typeof setTimeout>;
}

export class ProbeRouter {
  private readonly waiting = new Map<string, Waiter>();

  constructor(
    /** Hands the request to the content script of `tab` (`trace`: with a request for its trace); false when the tab has none or it does not take it. */
    private readonly toPage: (tab: number, rid: string, trace: boolean) => boolean,
    private readonly newId: () => string = () => crypto.randomUUID(),
    private readonly timeoutMs: number = PROBE_TIMEOUT_MS,
  ) {}

  /** Asks the page of `tab`, for its trace too when `trace`; `done` is called exactly once. */
  ask(tab: number, done: (a: ProbeAnswer) => void, trace = false): void {
    const rid = this.newId();
    const timer = setTimeout(() => {
      // Every other way out of the wait clears this timer first.
      this.waiting.delete(rid);
      done(unreachableAnswer());
    }, this.timeoutMs);
    this.waiting.set(rid, { tab, done, timer });
    if (!this.toPage(tab, rid, trace)) {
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
