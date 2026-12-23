/**
 * A tolerant match of a user message on the page against the text that was
 * sent, as the last resort after the normal rule (white space gone, or
 * letters and digits only; see `textKey` in src/content/adapter.ts) has
 * failed. A site may start drawing the user's own text another way (markdown:
 * fence lines and list markers gone, a language label and a button word
 * added), and Galamay must not lose a message or a reply silently when that
 * happens.
 *
 * It is used only while a send of Galamay's is on its way or tracked, and
 * only to say "yes, this is that message". It is never used to decide that a
 * message is not the user's own. Short texts are never matched this way: they
 * must match exactly by the normal rule.
 */

/** Both texts must have at least this many letters and digits, or the tolerant rule says no. */
export const LOOSE_MIN_KEY = 200;
/** A sent line counts only when its letters and digits are at least this many: a shorter one says too little. */
export const LOOSE_LINE_MIN = 12;
/** The share of the counted lines (by their length) that must be found in the page's text, in order. */
export const LOOSE_HIT_SHARE = 0.85;
/**
 * The page's key may be at least this share of the sent key's length. For a
 * cut message, which shows only the start, it is instead the share of the
 * page's own key that the found lines must make up.
 */
export const LOOSE_LENGTH_MIN = 0.6;
/** The page's key may be at most this share of the sent key's length. */
export const LOOSE_LENGTH_MAX = 1.4;
/** A sent text whose key is longer than this is never matched this way (the work stays small). */
export const LOOSE_SENT_MAX = 400_000;
/** For a cut message: the sent lines that end within the page's key length times this are counted. */
export const LOOSE_CUT_MARGIN = 1.1;
/** The most characters of the page's key looked at in all searches of one call: a failed search reads to the end. */
export const LOOSE_WORK_MAX = 20_000_000;

/** The letters and digits of a text in lower case (Unicode, composed form), nothing else. */
export function lettersKey(s: string): string {
  return s.normalize('NFC').toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
}

/** A last line with at least this many letters says enough to be looked for anywhere in the page's text. */
const LAST_LINE_SURE = 12;
/** What a site may add behind the text (a button's word), in letters. */
const LAST_LINE_ROOM = 24;

/**
 * Whether the page's text ends with the last line of the text sent, as far as
 * letters go (a site may draw a list number as a marker, which is no text). A
 * very short line must be the very end.
 */
export function endsAlike(pageText: string, sentText: string): boolean {
  if (endsWithLast(pageText, sentText)) return true;
  // A site that draws the message as markdown shows a link as its words, and a picture as no text.
  const drawn = sentText.replace(LINK, (_all, picture: string, words: string) => (picture === '' ? words : ''));
  // Nothing but a picture behind the instructions: their own end proves nothing.
  return drawn !== sentText && lettersKey(drawn) !== '' && !/\[\/galamay [a-z]+\]\s*$/i.test(drawn) && endsWithLast(pageText, drawn);
}

/** A markdown link or picture: `[words](address "title")`. */
const LINK = /(!?)\[([^[\]\n]*)\]\([^()\n]*(?:\([^()\n]*\)[^()\n]*)*\)/g;

function endsWithLast(pageText: string, sentText: string): boolean {
  const letters = (s: string): string => lettersKey(s).replace(/\p{N}/gu, '');
  const lines = sentText.split(/\r\n|\r|\n/);
  // A last line of digits only is compared as it is.
  const last = lines.findLast((l) => lettersKey(l) !== '') ?? '';
  const [page, want] = letters(last) === '' ? [lettersKey(pageText), lettersKey(last)] : [letters(pageText), letters(last)];
  if (want.length >= LAST_LINE_SURE) return page.includes(want);
  return want.length >= 4 ? page.slice(-(want.length + LAST_LINE_ROOM)).includes(want) : page.endsWith(want);
}

export interface LooseOptions {
  /** The site shows only the start of the message (its own "show more" control is there). */
  cut?: boolean;
}

/**
 * Whether `pageText`, as the page shows a user message, looks like `sentText`,
 * the text that was sent. Both are reduced to their letters and digits. Then
 * each line of the sent text with at least `LOOSE_LINE_MIN` of them is looked
 * for in the page's key, from left to right, each one after the one before:
 * a line that is not found leaves the place where it was. The text looks like
 * the sent one when the found lines make up at least `LOOSE_HIT_SHARE` of all
 * the counted lines and the page's key is between `LOOSE_LENGTH_MIN` and
 * `LOOSE_LENGTH_MAX` of the sent key's length.
 *
 * `cut`: only the sent lines that end within the page's key length plus 10
 * percent are counted, and the page's key may be as short as it is; instead,
 * the found lines must make up at least `LOOSE_LENGTH_MIN` of the page's own
 * key (a start made of a few sent lines and much else is not that message).
 */
export function looksLikeSent(pageText: string, sentText: string, opts: LooseOptions = {}): boolean {
  // A text with fewer characters than that has fewer letters and digits too.
  if (pageText.length < LOOSE_MIN_KEY || sentText.length < LOOSE_MIN_KEY) return false;
  const cut = opts.cut === true;
  const page = lettersKey(pageText);
  const sent = lettersKey(sentText);
  if (page.length < LOOSE_MIN_KEY || sent.length < LOOSE_MIN_KEY || sent.length > LOOSE_SENT_MAX) return false;
  if (page.length > sent.length * LOOSE_LENGTH_MAX) return false;
  if (!cut && page.length < sent.length * LOOSE_LENGTH_MIN) return false;

  const limit = cut ? Math.floor(page.length * LOOSE_CUT_MARGIN) : Number.POSITIVE_INFINITY;
  const lines: string[] = [];
  let offset = 0;
  let total = 0;
  for (const raw of sentText.split(/\r\n|\r|\n/)) {
    const key = lettersKey(raw);
    offset += key.length;
    if (offset > limit) break;
    if (key.length >= LOOSE_LINE_MIN) {
      lines.push(key);
      total += key.length;
    }
  }
  if (total === 0) return false;

  const need = total * LOOSE_HIT_SHARE;
  let hit = 0;
  let missed = 0;
  let at = 0;
  let work = 0;
  for (const line of lines) {
    const found = page.indexOf(line, at);
    if (found >= 0) {
      hit += line.length;
      work += found + line.length - at;
      at = found + line.length;
    } else {
      missed += line.length;
      work += page.length - at;
      // Too many lines are missing for the share to be reached: no need to look at the rest.
      if (total - missed < need || work > LOOSE_WORK_MAX) return false;
    }
  }
  if (cut && hit < page.length * LOOSE_LENGTH_MIN) return false;
  return hit >= need;
}
