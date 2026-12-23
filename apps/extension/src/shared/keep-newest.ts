/** Drops the oldest entries of a Map or Set (they keep the order they were added in) until at most `max` are left. */
export function keepNewest<K>(kept: { readonly size: number; keys(): Iterable<K>; delete(key: K): unknown }, max: number): void {
  for (const oldest of kept.keys()) {
    if (kept.size <= max) return;
    kept.delete(oldest);
  }
}
