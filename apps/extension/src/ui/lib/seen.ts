// Keeps approval buttons locked until what will change has been read, as the
// desktop app does (apps/desktop/src/lib/seen.ts and approval.ts): the end of
// a call's list of changes must have been wholly on screen, then ARM_DELAY_MS
// must pass. A request that appears under the pointer, such as the next
// step's request in the place of the one just answered, cannot be clicked
// through.

/** How long decision buttons stay locked after the end of the list was seen, in ms. */
export const ARM_DELAY_MS = 700;

/**
 * A Svelte action that reports once the element has been wholly on screen.
 * Once seen, it stays seen. Without IntersectionObserver there is no way to
 * tell, so the element counts as seen rather than locking forever.
 */
export function seen(node: Element, onSeen: () => void): { destroy(): void } {
  if (typeof IntersectionObserver === 'undefined') {
    onSeen();
    return { destroy() {} };
  }
  const io = new IntersectionObserver(
    (entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        io.disconnect();
        onSeen();
      }
    },
    { threshold: 1 },
  );
  io.observe(node);
  return {
    destroy() {
      io.disconnect();
    },
  };
}

/**
 * Which calls may be answered: each call is armed ARM_DELAY_MS after the end
 * of its list was seen. A call the panel has not shown before starts locked,
 * whatever was armed for the request before it. The panel keys a call by its
 * id and its preview, so a call sent again with other changes is read again.
 */
export class ArmedCalls {
  private readonly armed = new Set<string>();
  private readonly seenAt = new Set<string>();
  private readonly timers = new Map<string, ReturnType<typeof setTimeout>>();

  constructor(private readonly onChange: () => void) {}

  isArmed(callId: string): boolean {
    return this.armed.has(callId);
  }

  /** The end of the call's list has been on screen. */
  seen(callId: string): void {
    if (this.seenAt.has(callId)) return;
    this.seenAt.add(callId);
    this.timers.set(
      callId,
      setTimeout(() => {
        this.timers.delete(callId);
        this.armed.add(callId);
        this.onChange();
      }, ARM_DELAY_MS),
    );
  }

  dispose(): void {
    for (const t of this.timers.values()) clearTimeout(t);
    this.timers.clear();
  }
}
