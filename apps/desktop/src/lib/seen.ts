// A Svelte action that reports once an element has been on screen: used to
// keep approval buttons locked until the end of "what will change" has been
// in view. Once seen, it stays seen.

export function seen(node: Element, onSeen: () => void): { destroy(): void } {
  if (typeof IntersectionObserver === 'undefined') {
    // Every supported web view has IntersectionObserver; without it there is
    // no way to tell, so the list counts as seen rather than locking forever.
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
