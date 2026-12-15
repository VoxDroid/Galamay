// Light and dark: the octopus inks. The new colours spread from the button as
// a blot with an uneven edge. Without movement they simply change.

const POINTS = 90;

/** A blot around x, y; `wobble` is how uneven its edge is. */
export function blot(x: number, y: number, radius: number, wobble: number, seed: readonly [number, number, number]): string {
  const at = Array.from({ length: POINTS }, (_, i) => {
    const a = (i / POINTS) * Math.PI * 2;
    const n = 1 + wobble * (Math.sin(a * 3 + seed[0]) * 0.5 + Math.sin(a * 7 + seed[1]) * 0.32 + Math.sin(a * 13 + seed[2]) * 0.18);
    return `${(x + Math.cos(a) * radius * n).toFixed(1)}px ${(y + Math.sin(a) * radius * n).toFixed(1)}px`;
  });
  return `polygon(${at.join(',')})`;
}

export function spill(from: Element, still: boolean, change: () => void): void {
  if (still || typeof document.startViewTransition !== 'function') {
    change();
    return;
  }
  const r = from.getBoundingClientRect();
  const x = r.left + r.width / 2;
  const y = r.top + r.height / 2;
  const far = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y)) * 1.25;
  const seed = [Math.random() * 7, Math.random() * 7, Math.random() * 7] as const;
  const steps: [number, number][] = [
    [0, 0],
    [0.16, 0.42],
    [0.46, 0.3],
    [0.8, 0.2],
    [1.25, 0.1],
  ];
  const t = document.startViewTransition(change);
  t.ready.then(
    () =>
      document.documentElement.animate(
        { clipPath: steps.map(([q, wobble]) => blot(x, y, far * q, wobble, seed)) },
        { duration: 620, easing: 'cubic-bezier(.3,.1,.3,1)', pseudoElement: '::view-transition-new(root)' },
      ),
    // The browser skipped the transition: the colours have changed all the same.
    () => undefined,
  );
}
