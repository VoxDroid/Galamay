/** Drops the oldest entries of `map` (a Map keeps the order they were added in) until at most `max` are left. */
export function keepNewest<K>(map: Map<K, unknown>, max: number): void {
  for (const oldest of map.keys()) {
    if (map.size <= max) return;
    map.delete(oldest);
  }
}
