/**
 * The reader "Attach a page" runs inside a tab the user chose
 * (`scripting.executeScript`). The function is sent into the page as source,
 * so it uses nothing from outside its own body.
 *
 * It returns the title, the address without query and fragment (they can
 * hold secrets), and the text of the main content that is shown, with
 * headings and list items marked. Hidden elements, scripts and form fields
 * (passwords included) are never read. It only reads.
 */

export interface PageRead {
  title: string;
  url: string;
  text: string;
  /** The page holds more than was taken. */
  cut: boolean;
}

export function readPage(maxChars: number): PageRead | null {
  // The browser's PDF viewer is not a page of text.
  if (document.contentType === 'application/pdf') return null;
  const never = new Set(
    'script style noscript template input textarea select option optgroup datalist svg canvas iframe frame object embed video audio img map nav aside'.split(' '),
  );
  const blocks = new Set(
    'address article blockquote body caption dd details dialog div dl dt fieldset figcaption figure footer form header hr li main menu ol p pre section summary table tbody tfoot thead tr ul h1 h2 h3 h4 h5 h6'.split(' '),
  );

  /** Not shown at all, with everything inside it. */
  const gone = (el: Element, style: CSSStyleDeclaration): boolean => {
    if (el.hasAttribute('hidden') || el.hasAttribute('inert') || el.getAttribute('aria-hidden') === 'true') return true;
    if (el.localName === 'dialog' && !el.hasAttribute('open')) return true;
    if (style.display === 'none' || style.opacity === '0' || style.getPropertyValue('content-visibility') === 'hidden') return true;
    if (style.position !== 'absolute' && style.position !== 'fixed') return false;
    // Text for screen readers only, or pushed off the page.
    if (/^rect\((?:0(?:px)?,? ?){4}\)|^rect\((?:1px,? ?){4}\)/.test(style.getPropertyValue('clip')) || /^inset\((?:50|100)%/.test(style.clipPath)) return true;
    if (parseFloat(style.left) <= -999 || parseFloat(style.top) <= -999) return true;
    return style.overflow === 'hidden' && parseFloat(style.width) <= 1 && parseFloat(style.height) <= 1;
  };

  const read = (root: Element): { text: string; cut: boolean } => {
    const isBody = root === document.body;
    let out = '';
    const newlines = (n: number): void => {
      if (out === '') return;
      let have = 0;
      while (have < n && out[out.length - 1 - have] === '\n') have++;
      out = out.replace(/[ \t]+$/, '') + '\n'.repeat(n - have);
    };
    const walk = (node: Node, shown: boolean, pre: boolean, depth: number): void => {
      if (out.length > maxChars || depth > 500) return;
      if (node.nodeType === 3) {
        if (!shown) return;
        let s = node.textContent ?? '';
        if (!pre) {
          s = s.replace(/\s+/g, ' ');
          if (out === '' || /\s$/.test(out)) s = s.replace(/^ /, '');
        }
        out += s;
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
        out += '\n';
        return;
      }
      const visible = style.visibility !== 'hidden' && style.visibility !== 'collapse' && style.fontSize !== '0px';
      const heading = /^h([1-6])$/.exec(tag);
      // A cell stays on its row's line.
      const cell = tag === 'td' || tag === 'th';
      const block = !cell && (blocks.has(tag) || /^(block|flex|grid|list-item|table)/.test(style.display));
      const gap = heading !== null || tag === 'p' || tag === 'pre' || tag === 'table' || tag === 'blockquote' ? 2 : 1;
      if (block) newlines(gap);
      if (cell && el.previousElementSibling !== null) out += ' | ';
      if (heading !== null && visible) out += `${'#'.repeat(Number(heading[1]))} `;
      if (tag === 'li' && visible) out += '- ';
      const inPre = pre || tag === 'pre' || style.whiteSpace.startsWith('pre');
      // What is drawn: the shadow tree of a component, what a slot shows, or the children. A closed <details> shows its summary.
      let children: readonly Node[] = Array.from(el.shadowRoot?.childNodes ?? el.childNodes);
      if (tag === 'slot') {
        const assigned = (el as HTMLSlotElement).assignedNodes();
        if (assigned.length > 0) children = assigned;
      }
      if (tag === 'details' && !el.hasAttribute('open')) children = children.filter((c) => (c as Element).localName === 'summary');
      for (const child of children) walk(child, visible, inPre, depth + 1);
      if (block) newlines(gap);
    };
    walk(root, true, false, 0);
    let text = out.replace(/[ \t]+\n/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
    const cut = out.length > maxChars;
    // Never half of a character that takes two units.
    if (text.length > maxChars) text = text.slice(0, maxChars).replace(/[\ud800-\udbff]$/, '');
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
