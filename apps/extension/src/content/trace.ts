/**
 * A short record, for developers, of what the page adapter saw and decided:
 * a ring of the last entries, each one cheap line of fixed words.
 *
 * It holds NO page content. A text is built only from fixed words, numbers,
 * booleans, state names and `shortId` values. Never from message text,
 * titles, file names, matched text or the address itself. `add` also cleans
 * what it is given, so a stray character can never carry a word of the page:
 * anything outside the small set below becomes `_`.
 */
import { PROBE_TRACE_MAX, PROBE_TRACE_TEXT_MAX, type ProbeTraceEntry } from '../shared/protocol.ts';

/** The most entries kept. */
export const TRACE_MAX = PROBE_TRACE_MAX;
/** The most characters of one entry's text. */
export const TRACE_TEXT_MAX = PROBE_TRACE_TEXT_MAX;

export type TraceEntry = ProbeTraceEntry;

/** What a trace text may hold; every other character is replaced by `_`. */
const OUTSIDE = /[^a-z0-9 _:+\-=><.,()/#]/g;

export class Trace {
  private readonly items: TraceEntry[] = [];

  constructor(private readonly max: number = TRACE_MAX) {}

  /** Adds a line: lower case, cleaned, cut to `TRACE_TEXT_MAX`; an empty one is dropped. The oldest entry goes when the ring is full. */
  add(text: string): void {
    const clean = text.toLowerCase().replace(OUTSIDE, '_').slice(0, TRACE_TEXT_MAX);
    if (clean === '') return;
    this.items.push({ at: Date.now(), text: clean });
    if (this.items.length > this.max) this.items.shift();
  }

  /** The entries, oldest first (copies: the ring is never handed out). */
  list(): TraceEntry[] {
    return this.items.map((e) => ({ at: e.at, text: e.text }));
  }

  clear(): void {
    this.items.length = 0;
  }
}

/**
 * Six lower-case hex characters that stand for `s`, so two ids can be told
 * the same or different without showing them; `none` for null. A simple,
 * stable, non-cryptographic hash (FNV-1a, 32 bits): not a way to hide a
 * guessable value, only to keep the value out of the record.
 */
export function shortId(s: string | null): string {
  if (s === null) return 'none';
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return (h & 0xffffff).toString(16).padStart(6, '0');
}
