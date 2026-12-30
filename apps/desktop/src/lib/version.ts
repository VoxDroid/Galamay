/** Whether version `a` is older than `b`, number by number. False for anything that is not a dotted number. */
export function older(a: string, b: string): boolean {
  const parts = (v: string): number[] | null => (/^\d{1,9}(\.\d{1,9}){0,3}$/u.test(v) ? v.split('.').map(Number) : null);
  const x = parts(a);
  const y = parts(b);
  if (x === null || y === null) return false;
  const at = [0, 1, 2, 3].find((i) => (x[i] ?? 0) !== (y[i] ?? 0));
  return at !== undefined && (x[at] ?? 0) < (y[at] ?? 0);
}
