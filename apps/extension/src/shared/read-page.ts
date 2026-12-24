/**
 * The reader "Attach a page" runs inside a tab the user chose
 * (`scripting.executeScript`). The function is sent into the page as source,
 * so it uses nothing from outside its own body.
 *
 * It returns the title, the address without query and fragment (they can
 * hold secrets), and the text of the main content that is visible as far as
 * the page's styles tell, with headings and list items marked. Scripts and
 * form fields (passwords included) are never read. It only reads. It takes
 * one walk over the page and stops after `budgetMs`, saying the text is cut.
 */

export interface PageRead {
  title: string;
  url: string;
  text: string;
  /** The page was not read to its end: it is longer than what is taken, or took too long. */
  cut: boolean;
}

export function readPage(maxChars: number, budgetMs: number): PageRead | null {
  // The browser's PDF viewer is not a page of text.
  if (document.contentType === 'application/pdf') return null;
  const never = new Set(
    'script style noscript template input textarea select option optgroup datalist svg canvas iframe frame object embed video audio img map nav aside'.split(' '),
  );
  const blocks = new Set(
    'address article blockquote body caption dd details dialog div dl dt fieldset figcaption figure footer form header hr li main menu ol p pre section summary table tbody tfoot thead tr ul h1 h2 h3 h4 h5 h6'.split(' '),
  );

  const css = (style: CSSStyleDeclaration, name: string): string => style.getPropertyValue(name);
  const deadline = Date.now() + budgetMs;
  let late = false;

  /** Pushed far off the page: a length of a thousand pixels or more in the wrong direction. */
  const farOff = (v: string): boolean => v.endsWith('px') && parseFloat(v) <= -999;
  /** The box the element has on the page; null when the browser gives it none, and then its text is read. */
  const boxOf = (el: Element): DOMRect | null => (el.getClientRects().length > 0 ? el.getBoundingClientRect() : null);
  /**
   * A margin of a thousand pixels or more that really took the element's text
   * off the page. A full-width section pulls both sides out, or pads the pull
   * back in, and stays where it can be read.
   */
  const pushedByMargin = (el: Element, style: CSSStyleDeclaration): boolean => {
    const left = farOff(css(style, 'margin-left'));
    const top = farOff(css(style, 'margin-top'));
    const box = left || top ? boxOf(el) : null;
    if (box === null) return false;
    // Left of the page or above it: scrolling never goes there.
    if (box.right + window.scrollX <= 0 || box.bottom + window.scrollY <= 0) return true;
    /** Where the content starts, from the page's edge. */
    const start = (edge: number, side: string): number => edge + (parseFloat(css(style, `padding-${side}`)) || 0) + (parseFloat(css(style, `border-${side}-width`)) || 0);
    if (top && start(box.top + window.scrollY, 'top') <= -999) return true;
    const middle = /center|right|end/.test(css(style, 'text-align'));
    return left && !middle && !farOff(css(style, 'margin-right')) && start(box.left + window.scrollX, 'left') <= -999;
  };
  /** A `clip` or `clip-path` that leaves nothing. */
  const clipsAll = (style: CSSStyleDeclaration): boolean => {
    const clip = style.getPropertyValue('clip');
    const rect = /^rect\(([^)]*)\)/.exec(clip)?.[1]?.split(/[ ,]+/).map(parseFloat);
    if (rect?.length === 4) {
      const [top = 0, right = 9, bottom = 9, left = 0] = rect.map((n) => (Number.isNaN(n) ? undefined : n));
      if (right - left <= 1 || bottom - top <= 1) return true;
    }
    const path = style.getPropertyValue('clip-path');
    const inset = /^inset\(([^)]*)\)/.exec(path)?.[1];
    if (inset !== undefined) {
      const sides = inset.replace(/ round .*$/s, '').trim().split(/ +/).map((v) => (v.endsWith('%') ? parseFloat(v) : 0));
      const [t = 0, r = t, b = t, l = r] = sides;
      return t + b >= 100 || l + r >= 100;
    }
    if (/^(circle|ellipse)\(0(px|%)?[ )]/.test(path)) return true;
    const points = /^polygon\(([^)]*)\)/.exec(path)?.[1];
    return points !== undefined && points.split(',').every((pt) => /^ *0(px|%)? +0(px|%)? *$/.test(pt));
  };
  /** Scaled to nothing, or moved far off the page. */
  const transformedAway = (style: CSSStyleDeclaration): boolean => {
    const scale = style.getPropertyValue('scale');
    if (scale !== '' && scale.split(' ').some((v) => parseFloat(v) === 0)) return true;
    const t = style.getPropertyValue('transform');
    if (/scale(X|Y|3d)?\(0[,)]/.test(t)) return true;
    const m = /^matrix\(([^)]*)\)/.exec(t)?.[1]?.split(',').map(Number);
    if (m?.length === 6) {
      const [a = 1, b = 0, c = 0, d = 1, e = 0, f = 0] = m;
      return a * d - b * c === 0 || e <= -999 || f <= -999;
    }
    return /translate(X|Y|3d)?\([^)]*-\d{4,}(px)?/.test(t);
  };

  /** Not shown at all, with everything inside it. */
  const gone = (el: Element, style: CSSStyleDeclaration): boolean => {
    if (el.hasAttribute('hidden') || el.hasAttribute('inert') || el.getAttribute('aria-hidden') === 'true') return true;
    if (el.localName === 'dialog' && !el.hasAttribute('open')) return true;
    if (css(style, 'display') === 'none' || parseFloat(css(style, 'opacity')) === 0 || style.getPropertyValue('content-visibility') === 'hidden') return true;
    if (/opacity\(0%?\)/.test(style.getPropertyValue('filter'))) return true;
    if (farOff(css(style, 'text-indent')) || parseFloat(css(style, 'text-indent')) >= 999) return true;
    if (pushedByMargin(el, style) || transformedAway(style)) return true;
    // The body and the root pass their overflow to the window: their size hides nothing.
    if (el !== document.body && el !== document.documentElement && css(style, 'display') !== 'contents' && css(style, 'display') !== 'inline') {
      const clips = /hidden|clip/.test(`${css(style, 'overflow')} ${css(style, 'overflow-x')} ${css(style, 'overflow-y')}`);
      if (clips) {
        // By the box it really has: a cell with `max-width: 0` still has its column's width.
        const box = boxOf(el);
        if (box !== null && (box.width <= 1 || box.height <= 1)) return true;
      }
    }
    const position = css(style, 'position');
    if (position === 'relative' || position === 'sticky') return farOff(css(style, 'left')) || farOff(css(style, 'top'));
    if (position !== 'absolute' && position !== 'fixed') return false;
    // Text for screen readers only, or pushed off the page.
    if (clipsAll(style)) return true;
    if (farOff(css(style, 'left')) || farOff(css(style, 'top')) || farOff(css(style, 'right')) || farOff(css(style, 'bottom'))) return true;
    if (position !== 'fixed' || el.getClientRects().length === 0) return false;
    // Fixed outside the window: scrolling never brings it in.
    const at = el.getBoundingClientRect();
    return at.right <= 0 || at.bottom <= 0 || at.left >= window.innerWidth || at.top >= window.innerHeight;
  };
  /** The text itself draws nothing here; an element inside may still set its own. */
  const unseenText = (style: CSSStyleDeclaration): boolean => {
    if (css(style, 'visibility') === 'hidden' || css(style, 'visibility') === 'collapse') return true;
    if (css(style, 'font-size').endsWith('px') && parseFloat(css(style, 'font-size')) < 2) return true;
    const colour = style.getPropertyValue('-webkit-text-fill-color') || css(style, 'color');
    const clear = colour === 'transparent' || /^(rgba|hsla)\(.*, *0(\.0+)?\)$/.test(colour) || /\/ *0%?\)$/.test(colour);
    // Gradient text is painted by its background.
    return clear && !/\btext\b/.test(`${style.getPropertyValue('background-clip')} ${style.getPropertyValue('-webkit-background-clip')}`);
  };

  const read = (root: Element): { text: string; cut: boolean } => {
    const isBody = root === document.body;
    // The text is only ever added to: nothing is searched or rewritten in what is already there.
    const parts: string[] = [];
    let size = 0;
    /** Line ends and spaces waiting for the next text: written only if one comes. */
    let breaks = 0;
    let gap = '';
    const newline = (least: number): void => {
      gap = '';
      if (size > 0) breaks = Math.max(breaks, least);
    };
    const lineEnd = (): void => newline(Math.min(2, breaks + 1));
    const put = (s: string): void => {
      const body = s.trimEnd();
      if (body === '') {
        if (gap.length < 200) gap += s.slice(0, 200);
        return;
      }
      const lead = `${'\n'.repeat(breaks)}${gap}`;
      parts.push(lead, body);
      size += lead.length + body.length;
      breaks = 0;
      gap = s.slice(body.length, body.length + 200);
    };
    let seen = 0;
    const isText = (node: Node): node is Text => node.nodeType === 3;
    const walk = (node: Node, shown: boolean, pre: boolean, depth: number): void => {
      if (late || size > maxChars || depth > 500) return;
      if ((++seen & 31) === 0 && Date.now() > deadline) late = true;
      if (isText(node)) {
        if (!shown) return;
        const s = node.textContent.slice(0, maxChars + 1);
        if (pre) {
          s.split('\n').forEach((line, i) => {
            if (i > 0) lineEnd();
            if (line !== '') put(line);
          });
          return;
        }
        let flat = s.replace(/\s+/g, ' ');
        if (flat.startsWith(' ') && (size === 0 || breaks > 0 || gap.endsWith(' '))) flat = flat.slice(1);
        if (flat !== '') put(flat);
        return;
      }
      if (node.nodeType !== 1) return;
      const el = node as Element;
      const tag = el.localName;
      if (never.has(tag)) return;
      // What the user typed into an editor is a form field too.
      const editable = el.getAttribute('contenteditable');
      if (editable !== null && editable !== 'false') return;
      // With no main content marked, the page's own header and footer are left out.
      if (isBody && (tag === 'header' || tag === 'footer') && el.closest('article') === null) return;
      const style = getComputedStyle(el);
      if (gone(el, style)) return;
      if (tag === 'br') {
        lineEnd();
        return;
      }
      const visible = !unseenText(style);
      const heading = /^h([1-6])$/.exec(tag);
      // A cell stays on its row's line.
      const cell = tag === 'td' || tag === 'th';
      const block = !cell && (blocks.has(tag) || /^(block|flex|grid|list-item|table)/.test(css(style, 'display')));
      const lines = heading !== null || tag === 'p' || tag === 'pre' || tag === 'table' || tag === 'blockquote' ? 2 : 1;
      if (block) newline(lines);
      if (cell && el.previousElementSibling !== null) put(' | ');
      if (heading !== null && visible) put(`${'#'.repeat(Number(heading[1]))} `);
      if (tag === 'li' && visible) put('- ');
      const inPre = pre || tag === 'pre' || css(style, 'white-space').startsWith('pre');
      // What is drawn: the shadow tree of a component, what a slot shows, or the children. A closed <details> shows its summary.
      let children: ArrayLike<Node> = el.shadowRoot?.childNodes ?? el.childNodes;
      if (tag === 'slot') {
        const assigned = (el as HTMLSlotElement).assignedNodes();
        if (assigned.length > 0) children = assigned;
      }
      const summaryOnly = tag === 'details' && !el.hasAttribute('open');
      for (let i = 0; i < children.length; i++) {
        const child = children[i];
        if (child === undefined || (summaryOnly && (child as Element).localName !== 'summary')) continue;
        walk(child, visible, inPre, depth + 1);
      }
      if (block) newline(lines);
    };
    walk(root, true, false, 0);
    let text = parts.join('').trim();
    const cut = late || size > maxChars;
    // Never half of a character that takes two units.
    if (text.length > maxChars) {
      const last = text.charCodeAt(maxChars - 1);
      text = text.slice(0, last >= 0xd800 && last <= 0xdbff ? maxChars - 1 : maxChars);
    }
    return { text, cut };
  };

  const shownUpTo = (el: Element): boolean => {
    for (let e: Element | null = el; e !== null; e = e.parentElement) if (gone(e, getComputedStyle(e))) return false;
    return true;
  };
  const main = Array.from(document.querySelectorAll('main, [role="main"]')).find(shownUpTo);
  let result = main === undefined ? null : read(main);
  // An SVG or XML document has no body: nothing is read of it.
  if (result === null || result.text === '') result = document.querySelector('body') === null ? { text: '', cut: false } : read(document.body);
  return {
    title: document.title.replace(/\s+/g, ' ').trim().slice(0, 300),
    url: `${location.origin}${location.pathname}`,
    text: result.text,
    cut: result.cut,
  };
}
