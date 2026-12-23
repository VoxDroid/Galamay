/**
 * The code of a code box from the page's own data, for a site that draws a
 * box as an editor before its code is all there (Qwen): then the exact text
 * is nowhere in the page's elements. The site is built with React, which
 * keeps what each element was drawn from on the element itself, in fields
 * only a script in the page's own world can see. `src/page/code.ts` is that
 * script. It only reads: asked by an event on a box, it answers with the
 * box's text in another event, and it knows and says nothing else.
 *
 * The answer comes from the page, as every word of a reply does. It is used
 * only when it agrees with what the page draws (`agrees`).
 */

/** Asks for the code of the box it is sent to. */
export const ASK_EVENT = 'galamay-code-ask';
/** Answers on the same box, at once: `detail` is the code, or '' when it is not known. */
export const ANSWER_EVENT = 'galamay-code';

/** How far above a box's element the component is looked for that was given the code. */
const LEVELS = 4;

interface Fiber {
  memoizedProps?: unknown;
  return?: Fiber | null;
  alternate?: Fiber | null;
}

function codeProp(fiber: Fiber | null | undefined): string | null {
  const props = fiber?.memoizedProps;
  if (typeof props !== 'object' || props === null) return null;
  const token = (props as Record<string, unknown>)['token'];
  if (typeof token !== 'object' || token === null) return null;
  const { type, text } = token as Record<string, unknown>;
  return type === 'code' && typeof text === 'string' ? text : null;
}

/** In the page's world: the code the site drew `box` from, null when it is not found. */
export function codeFromPage(box: Element): string | null {
  const key = Object.keys(box).find((k) => k.startsWith('__reactFiber$'));
  if (key === undefined) return null;
  let fiber = (box as unknown as Record<string, Fiber | null | undefined>)[key];
  for (let i = 0; i <= LEVELS && fiber !== null && fiber !== undefined; i++) {
    // React keeps the drawing now shown and the one before it, and the element may point to either. Code only grows.
    const now = codeProp(fiber);
    const other = codeProp(fiber.alternate);
    if (now !== null || other !== null) return (other?.length ?? -1) > (now?.length ?? -1) ? other : now;
    fiber = fiber.return;
  }
  return null;
}

/** In the page's world: answers for the boxes `selector` matches. */
export function answerForCode(doc: Document, selector: string): void {
  doc.addEventListener(
    ASK_EVENT,
    (e) => {
      const box = e.target;
      if (!(box instanceof Element) || !box.matches(selector)) return;
      box.dispatchEvent(new CustomEvent(ANSWER_EVENT, { detail: codeFromPage(box) ?? '' }));
    },
    { capture: true },
  );
}

/** In Galamay's own world: the code of `box`, null when the page's script is not there or does not know it. */
export function askPageForCode(box: Element): string | null {
  let code: string | null = null;
  const take = (e: Event): void => {
    const d: unknown = (e as CustomEvent<unknown>).detail;
    if (typeof d === 'string' && d !== '') code = d;
  };
  box.addEventListener(ANSWER_EVENT, take);
  try {
    box.dispatchEvent(new CustomEvent(ASK_EVENT));
  } finally {
    box.removeEventListener(ANSWER_EVENT, take);
  }
  return code;
}

/** A drawn line this long may have been cut by the editor (Monaco's own limit is 10,000 characters). */
const LONG_LINE = 9_000;

/**
 * Whether `code` is what the editor draws: every drawn line is in it, in any
 * order, white space aside (editors draw spaces and tabs their own ways).
 * True when nothing is drawn, as for a box out of view.
 */
export function agrees(code: string, drawn: readonly string[]): boolean {
  const bare = (s: string): string => s.replace(/\s+/g, '');
  const all = bare(code);
  return drawn.every((line) => line.length >= LONG_LINE || all.includes(bare(line)));
}
