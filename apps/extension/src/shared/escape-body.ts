/**
 * Galamay's block markers, defused in text that comes from somewhere else: the
 * same rule the engine puts every result body through (`escape_body`,
 * crates/galamay-protocol/src/text.rs), with the same test cases.
 *
 * Closing markers anywhere (`[/result]`, `[/galamay results]`, `[/processes]`)
 * get a backslash before their `]`; an opening marker at the start of a line,
 * after spaces or tabs, gets one before its `[`. Letter case does not count.
 * One pass, linear in the input.
 */
const CLOSERS = ['[/result]', '[/galamay results]', '[/processes]'];
const OPENERS = ['[processes]', '[result ', '[result\t', '[result]', '[galamay results]', '[galamay instructions]'];

/** Whether `marker` (lower case ASCII) is at `at`, in any letter case. */
function matchesAt(s: string, at: number, marker: string): boolean {
  if (at + marker.length > s.length) return false;
  for (let i = 0; i < marker.length; i++) {
    let c = s.charCodeAt(at + i);
    // ASCII letters only: no other character counts as one of them.
    if (c >= 65 && c <= 90) c += 32;
    if (c !== marker.charCodeAt(i)) return false;
  }
  return true;
}

export function escapeBody(body: string): string {
  const out: string[] = [];
  let copied = 0;
  let lineStart = true;
  let i = 0;
  while (i < body.length) {
    if (lineStart) {
      lineStart = false;
      while (body[i] === ' ' || body[i] === '\t') i++;
      if (body[i] === '[' && OPENERS.some((m) => matchesAt(body, i, m))) {
        out.push(body.slice(copied, i), '\\');
        copied = i;
      }
      continue;
    }
    const c = body[i];
    if (c === '[') {
      const marker = CLOSERS.find((m) => matchesAt(body, i, m));
      if (marker !== undefined) {
        const end = i + marker.length;
        out.push(body.slice(copied, end - 1), '\\]');
        copied = end;
        i = end;
        continue;
      }
    }
    if (c === '\n' || c === '\r') lineStart = true;
    i++;
  }
  if (out.length === 0) return body;
  out.push(body.slice(copied));
  return out.join('');
}
