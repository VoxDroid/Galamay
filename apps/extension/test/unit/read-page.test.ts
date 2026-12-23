// @vitest-environment jsdom
/**
 * The reader of "Attach a page", called as the module's own function
 * (attach-page.test.ts runs it from its source, as the browser gets it). The
 * user attaches what they see: text the page hides must not reach the chat,
 * where it could steer the AI, and text they do see must not be lost.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { readPage, type PageRead } from '../../src/shared/read-page.ts';

function body(html: string): void {
  const parsed = new DOMParser().parseFromString(html, 'text/html');
  document.body.replaceChildren(...Array.from(parsed.body.childNodes).map((n) => document.importNode(n, true)));
}

function read(html: string, max = 100_000, budget = 60_000): PageRead {
  body(html);
  const out = readPage(max, budget);
  if (out === null) throw new Error('not read');
  return out;
}

const text = (html: string, max?: number): string => read(html, max).text;

/** jsdom lays nothing out: an element with `data-box="left top width height"` has that box, any other none. */
function layout(): void {
  const of = (el: Element): DOMRect | null => {
    const [left, top, width, height] = el.getAttribute('data-box')?.split(' ').map(Number) ?? [];
    if (left === undefined || top === undefined || width === undefined || height === undefined) return null;
    return { left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON: () => null };
  };
  vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function (this: Element) {
    const box = of(this);
    return (box === null ? [] : [box]) as unknown as DOMRectList;
  });
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    return of(this) ?? { left: 0, top: 0, width: 0, height: 0, right: 0, bottom: 0, x: 0, y: 0, toJSON: () => null };
  });
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  document.body.removeAttribute('style');
  document.body.replaceChildren();
  Reflect.deleteProperty(document, 'contentType');
});

describe('what the user does not see is not read', () => {
  /** `[how it is hidden, the style, the box the browser gives it]`. */
  const hidden: Array<[string, string, string?]> = [
    ['not displayed', 'display:none'],
    ['clear', 'opacity:0'],
    ['skipped by the browser', 'content-visibility:hidden'],
    ['filtered to nothing', 'filter:opacity(0%)'],
    ['indented off the page to the left', 'text-indent:-9999px'],
    ['indented off the page to the right', 'text-indent:9999px'],
    ['narrower than a dot, cut off', 'overflow:hidden', '0 0 1 40'],
    ['lower than a dot, clipped', 'overflow-y:clip', '0 0 800 1'],
    ['moved off to the left', 'position:relative;left:-5000px'],
    ['moved off upwards while sticky', 'position:sticky;top:-5000px'],
    ['placed off to the left', 'position:absolute;left:-5000px'],
    ['placed off above', 'position:absolute;top:-5000px'],
    ['placed off to the right', 'position:absolute;right:-5000px'],
    ['placed off below', 'position:fixed;bottom:-5000px'],
    ['fixed left of the window', 'position:fixed', '-300 10 200 20'],
    ['fixed above the window', 'position:fixed', '10 -300 200 20'],
    ['fixed right of the window', 'position:fixed', '9000 10 200 20'],
    ['fixed below the window', 'position:fixed', '10 9000 200 20'],
    ['clipped to no width', 'position:absolute;clip:rect(0px, 0px, 20px, 0px)'],
    ['clipped to no height', 'position:absolute;clip:rect(5px, 20px, 5px, 0px)'],
    ['inset from top and bottom until nothing is left', 'position:absolute;clip-path:inset(50%)'],
    ['inset from both sides', 'position:absolute;clip-path:inset(0 50% round 4px)'],
    ['inset from one side', 'position:absolute;clip-path:inset(0% 0% 0% 100%)'],
    ['clipped to a circle of no size', 'position:absolute;clip-path:circle(0px)'],
    ['clipped to an ellipse of no size', 'position:absolute;clip-path:ellipse(0% 0%)'],
    ['clipped to a polygon of one point', 'position:absolute;clip-path:polygon(0 0, 0px 0px, 0% 0%)'],
    ['scaled to nothing', 'scale:0'],
    ['flattened in one direction', 'scale:1 0'],
    ['transformed to nothing', 'transform:scale(0)'],
    ['transformed flat', 'transform:scaleY(0)'],
    ['a matrix that flattens', 'transform:matrix(0, 0, 0, 0, 0, 0)'],
    ['a matrix that moves it off to the left', 'transform:matrix(1, 0, 0, 1, -5000, 0)'],
    ['a matrix that moves it off above', 'transform:matrix(1, 0, 0, 1, 0, -5000)'],
    ['translated off', 'transform:translate(-5000px, 0px)'],
    ['margin that pulls it left of the page', 'margin-left:-9999px', '-9999 0 200 20'],
    ['margin that pulls it above the page', 'margin-top:-9999px', '0 -9999 200 20'],
    ['margin that starts its text above the page', 'margin-top:-9999px', '0 -9999 200 20000'],
    ['margin that starts its text left of the page', 'margin-left:-9999px', '-9999 0 10799 20'],
    ['invisible', 'visibility:hidden'],
    ['collapsed', 'visibility:collapse'],
    ['too small to see', 'font-size:1px'],
    ['written in no colour', 'color:transparent'],
    ['written in a clear colour', 'color:rgba(10, 20, 30, 0)'],
    ['filled with no colour', '-webkit-text-fill-color:transparent'],
  ];

  it.each(hidden)('text %s', (_how, style, box) => {
    layout();
    const at = box === undefined ? '' : `data-box="${box}"`;
    const out = text(`<main><p>seen</p><div style="${style}" ${at}>secret orders</div><p>after</p></main>`);
    expect(out).not.toContain('secret');
    expect(out).toBe('seen\n\nafter');
  });

  it.each([
    ['marked hidden', '<div hidden>secret</div>'],
    ['inert', '<div inert>secret</div>'],
    ['hidden from readers', '<div aria-hidden="true">secret</div>'],
    ['a dialog that is not open', '<dialog>secret</dialog>'],
    ['a menu of the page', '<nav>secret</nav>'],
    ['a side column', '<aside>secret</aside>'],
    ['a script', '<script>secret()</script>'],
    ['a password field', '<input type="password" value="secret">'],
    ['a text area', '<textarea>secret</textarea>'],
    ['a list to choose from', '<select><option>secret</option></select>'],
    ['an editor', '<div contenteditable>secret</div>'],
    ['an editor set on', '<div contenteditable="true">secret</div>'],
    ['a plain text editor', '<div contenteditable="plaintext-only">secret</div>'],
    ['a comment in the source', '<!-- secret -->'],
  ])('%s', (_what, html) => {
    expect(text(`<main><p>seen</p>${html}</main>`)).toBe('seen');
  });
});

describe('what the user does see is read', () => {
  it.each<[string, string, string?]>([
    ['that says it can be edited but is not', ''],
    ['with a little negative margin', 'margin-left:-20px;margin-top:-4px', '0 0 200 20'],
    ['with a far margin and no box to judge by', 'margin-left:-9999px'],
    ['pulled off and padded back in', 'margin-left:-9999px;padding-left:9999px', '-9999 0 10799 20'],
    ['pulled off and brought back by its border', 'margin-top:-9999px;border-top:9999px solid', '0 -9999 800 20000'],
    ['centred in a section pulled to the full width', 'margin-left:-9999px;text-align:center', '-9999 0 20000 20'],
    ['in a section pulled out on both sides', 'margin-left:-9999px;margin-right:-9999px', '-9999 0 20000 20'],
    ['clipped by a box of its full size', 'overflow:hidden', '0 0 800 40'],
    ['that would clip but has no box', 'overflow:hidden'],
    ['moved a little', 'position:relative;left:-4px;top:2px'],
    ['placed on the page', 'position:absolute;left:10px'],
    ['fixed without a box', 'position:fixed'],
    ['fixed inside the window', 'position:fixed', '10 10 200 20'],
    ['with a clip that leaves room', 'position:absolute;clip:rect(0px, 100px, 20px, 0px)'],
    ['with a clip left open', 'position:absolute;clip:rect(auto, auto, auto, auto)'],
    ['with a clip of another form', 'position:absolute;clip:rect(0px, 0px)'],
    ['inset a little', 'position:absolute;clip-path:inset(10% 5%)'],
    ['inset by lengths', 'position:absolute;clip-path:inset(2px)'],
    ['clipped to a circle', 'position:absolute;clip-path:circle(50px)'],
    ['clipped to a shape with room in it', 'position:absolute;clip-path:polygon(0 0, 100px 0, 0 100px)'],
    ['scaled up', 'scale:2'],
    ['turned by a matrix', 'transform:matrix(1, 0, 0, 1, 5, 5)'],
    ['rotated', 'transform:rotate(3deg)'],
    ['centred by a translation', 'transform:translateX(-50%)'],
    ['in gradient letters', 'background-clip:text;-webkit-text-fill-color:transparent'],
    ['small but readable', 'font-size:9px'],
  ])('text %s', (_how, style, box) => {
    layout();
    const at = box === undefined ? '' : `data-box="${box}"`;
    expect(text(`<main><div contenteditable="false" style="${style}" ${at}>wanted words</div></main>`)).toBe('wanted words');
  });

  it('a part made visible inside an invisible one, without the marks of what stays unseen', () => {
    const out = text(`<main>
      <h2 style="visibility:hidden"><span style="visibility:visible">shown heading</span></h2>
      <ul><li style="visibility:hidden"><span style="visibility:visible">shown item</span></li></ul>
    </main>`);
    expect(out).toContain('shown heading');
    expect(out).toContain('shown item');
    expect(out).not.toContain('#');
    expect(out).not.toContain('- ');
  });

  it('an open dialog, and all of an open section', () => {
    expect(text('<main><dialog open>asked</dialog><details open><summary>More</summary><p>inside</p></details></main>')).toBe('asked\nMore\n\ninside');
  });

  it('only the summary of a closed section', () => {
    expect(text('<main><details><summary>More</summary>loose words<p>inside</p></details></main>')).toBe('More');
  });
});

describe('a browser that tells no fill colour of text', () => {
  it('still goes by the colour of the text', () => {
    const styles = window.getComputedStyle.bind(window);
    vi.spyOn(globalThis, 'getComputedStyle').mockImplementation((el) => {
      const style = styles(el);
      const get = style.getPropertyValue.bind(style);
      vi.spyOn(style, 'getPropertyValue').mockImplementation((name) => (name === '-webkit-text-fill-color' ? '' : get(name)));
      return style;
    });
    expect(text('<main><p>seen</p><p style="color:transparent">secret</p></main>')).toBe('seen');
  });
});

describe('the shape of the text', () => {
  it('marks headings and list items, keeps a row on a line and an empty line between paragraphs', () => {
    const out = text(`<main>
      <h1>Title</h1>
      <p>One <em>two</em> <span> </span> three<br>four</p>
      <ol><li>first</li><li>second</li></ol>
      <table><tr><th>Name</th><th>Size</th></tr><tr><td>app</td><td>4 MB</td></tr></table>
      <blockquote>said</blockquote>
      <div style="display:flex">flex row</div><span style="display:block">a block span</span>
    </main>`);
    expect(out).toBe('# Title\n\nOne two three\nfour\n\n- first\n- second\n\nName | Size\napp | 4 MB\n\nsaid\n\nflex row\na block span');
  });

  it('never leaves more than one empty line', () => {
    expect(text('<main><p>a</p><br><br><br><br><p>b</p></main>')).toBe('a\n\nb');
  });

  it('keeps the lines and spaces of preformatted text', () => {
    expect(text('<main><pre>if x:\n    go()\n\n\n\nend</pre><div style="white-space:pre-wrap">two  spaces\nnext</div></main>')).toBe('if x:\n    go()\n\nend\n\ntwo  spaces\nnext');
  });

  it('takes no more than a short run of the spaces between two words that sit in elements of their own', () => {
    const out = text(`<main><pre>a<b>${' '.repeat(200)}</b><i>${' '.repeat(50)}</i>b</pre></main>`);
    expect(out).toBe(`a${' '.repeat(200)}b`);
  });

  it('reads the shadow tree of a component, with what the page puts into its slot', () => {
    body('<main><x-card><b>from the page</b></x-card> <x-empty></x-empty></main>');
    const card = document.querySelector('x-card');
    const empty = document.querySelector('x-empty');
    if (card === null || empty === null) throw new Error('no component');
    const element = (tag: string, words: string): HTMLElement => Object.assign(document.createElement(tag), { textContent: words });
    card.attachShadow({ mode: 'open' }).append(element('div', 'card head'), element('slot', 'unused words'));
    empty.attachShadow({ mode: 'open' }).append(element('slot', 'words of the slot'));
    expect(readPage(1000, 60_000)?.text).toBe('card head\nfrom the page words of the slot');
  });
});

describe('which part of the page is read', () => {
  it('the first main content that is shown', () => {
    const out = text('<div>around</div><div style="display:none"><main>old view</main></div><div role="main">the article</div>');
    expect(out).toBe('the article');
  });

  it('the body when the main content holds no text', () => {
    expect(text('<main> </main><div>all there is</div>')).toBe('all there is');
  });

  it("the body without the page's own header and footer, keeping those of an article", () => {
    const out = text('<header>logo</header><article><header>by someone</header><p>story</p><footer>notes</footer></article><footer>legal</footer>');
    expect(out).toBe('by someone\n\nstory\n\nnotes');
  });

  it('nothing of a body that is hidden', () => {
    document.body.setAttribute('style', 'display:none');
    expect(read('<main>x</main>')).toMatchObject({ text: '', cut: false });
  });

  it('nothing of a document that has no body', () => {
    const real = document.body;
    real.remove();
    try {
      expect(readPage(1000, 60_000)).toMatchObject({ text: '', cut: false });
    } finally {
      document.documentElement.append(real);
    }
  });

  it('nothing at all of the PDF viewer', () => {
    Object.defineProperty(document, 'contentType', { value: 'application/pdf', configurable: true });
    body('<main>x</main>');
    expect(readPage(1000, 60_000)).toBeNull();
  });

  it('the address without its query and fragment, and the title on one line, not too long', () => {
    history.replaceState(null, '', '/reset?token=abc123#key=xyz');
    document.title = `  A \n  title  ${'t'.repeat(400)}`;
    const out = read('<main>x</main>');
    expect(out.url).toBe(`${location.origin}/reset`);
    expect(out.title).toBe(`A title ${'t'.repeat(292)}`);
  });
});

describe('a page longer than what is taken', () => {
  it('is cut at the limit and says so', () => {
    const out = read('<main><p>abcdefgh</p><p>never reached</p></main>', 5);
    expect(out).toMatchObject({ text: 'abcde', cut: true });
  });

  it('is not said to be cut when it fits exactly', () => {
    expect(read('<main>abcde</main>', 5)).toMatchObject({ text: 'abcde', cut: false });
  });

  it('is never cut through the two units of one character', () => {
    const out = read('<main>ab\u{1D400}cd</main>', 3);
    expect(out).toMatchObject({ text: 'ab', cut: true });
  });

  it('keeps a whole character that ends at the limit', () => {
    expect(read('<main>a\u{1D400}cd</main>', 3)).toMatchObject({ text: 'a\u{1D400}', cut: true });
  });

  it('is left where it is when the time is up, and says so', () => {
    const many = Array.from({ length: 100 }, (_, i) => `<p>line ${String(i)}</p>`).join('');
    const out = read(`<main>${many}</main>`, 100_000, -1);
    expect(out.cut).toBe(true);
    expect(out.text).toContain('line 0');
    expect(out.text).not.toContain('line 99');
  });

  it('reads a page nested far too deep without failing', () => {
    const out = text(`<main><p>top</p>${'<div>'.repeat(600)}bottom${'</div>'.repeat(600)}</main>`);
    expect(out).toContain('top');
  });
});
