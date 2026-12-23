/**
 * A small status chip on the chat page: a glyph and a word or two (idle,
 * working, needs approval, paused, not sent, needs you, file waiting) and nothing else.
 *
 * It sits in a closed shadow root, so page scripts get `null` from
 * `shadowRoot` and page styles cannot reach inside; its own styles are
 * scoped to that root and cannot reach the page. The only text it can ever
 * hold is one of `CHIP_WORDS`, and after it a line from the background's
 * activity or, when the site needs the user, one of `NEEDS_YOU_WORDS`, or,
 * while a page file waits, `FILE_WAITING_WORDS`, or, once the extension is
 * gone from the page, `RELOAD_WORDS`; anything else is refused. No local content (cards, previews, file names,
 * results) ever goes into it.
 *
 * The chip fades after a few seconds with no change of its word, so text
 * under it shows a little more. The fade is a CSS animation: a change of
 * word starts it again by switching to a twin of it (`data-fade`), with no
 * timer and no layout read. A fixed chip lets every click through, so CSS
 * cannot see the pointer on it; while it is faded, a pointer listener
 * checks where the pointer is and brings it back to full while it is over it.
 *
 * Its word is set in the design's text face, loaded from the extension's own
 * files (the one web accessible resource, for the provider origins only)
 * under a family name of its own. When the font cannot load, the chip falls
 * back to the system face and stays readable.
 */
import tokens from '../generated/tokens.css?inline';
import chipCss from './chip.css?inline';
import { CHIP_GLYPHS } from '../generated/chip-glyphs.ts';
import { CHIP_FONT_FAMILY } from '../shared/assets.ts';
import { CHIP_WORDS, type ChipWord } from '../shared/internal.ts';
import { markImage, type MarkUrls } from './mark.ts';
import { activityText, FILE_WAITING_WORDS, needsYouWords, RELOAD_WORDS, STILL_WORKING, ticks, type Activity } from '../shared/activity.ts';
import type { AdapterState } from '../shared/protocol.ts';
import { language, trKey, trMark, type Key } from '../generated/i18n/tr.ts';

const SVG_NS = 'http://www.w3.org/2000/svg';

/** Tokens normally sit on :root; here they go on the chip itself, out of the page's reach. */
export function chipStyles(): string {
  return `${tokens.replace(/:root\b/g, '.chip')}\n${chipCss}`;
}

export function isChipWord(x: unknown): x is ChipWord {
  return typeof x === 'string' && (CHIP_WORDS as readonly string[]).includes(x);
}

/** The palette and glyph of each chip word, as in the side panel. */
export const CHIP_LOOK: Readonly<Record<ChipWord, { palette: string; glyph: keyof typeof CHIP_GLYPHS }>> = {
  idle: { palette: 'waiting', glyph: 'waiting' },
  working: { palette: 'running', glyph: 'running' },
  'needs approval': { palette: 'approval', glyph: 'needs-approval' },
  paused: { palette: 'paused', glyph: 'paused' },
  'not sent': { palette: 'failed', glyph: 'failed' },
  // Quiet: the look of idle, with its own word.
  off: { palette: 'waiting', glyph: 'waiting' },
  'not in use': { palette: 'waiting', glyph: 'waiting' },
  // A message sent now goes out without Galamay: the user should see it before they send.
  'not connected': { palette: 'paused', glyph: 'paused' },
  // The site waits for the user: the look of paused (the site, not the user, holds things up).
  'needs you': { palette: 'paused', glyph: 'paused' },
  // Galamay waits for the user's message to take their file.
  'file waiting': { palette: 'paused', glyph: 'paused' },
};

/** Each chip word as it is drawn: the word itself stays English wherever it is stored, sent and compared. */
export const CHIP_TEXT: Readonly<Record<ChipWord, Key>> = {
  idle: trMark('idle'),
  working: trMark('working'),
  'needs approval': trMark('needs approval'),
  paused: trMark('paused'),
  'not sent': trMark('not sent'),
  off: trMark('off'),
  'not in use': trMark('not in use'),
  'not connected': trMark('not connected'),
  'needs you': trMark('needs you'),
  'file waiting': trMark('file waiting'),
};

/** The words `needs you` and `file waiting` take the place of: while the site needs the user, they show nothing the user must know more. The rest (approval, not sent, off, not in use) stay. */
const GIVES_WAY: ReadonlySet<ChipWord> = new Set<ChipWord>(['idle', 'working', 'paused']);

/** The word the chip shows, from the background's word, the adapter's state on the page and whether a page file waits. */
export function chipWordFor(background: ChipWord, state: AdapterState | null, fileHeld = false): ChipWord {
  if (!GIVES_WAY.has(background)) return background;
  if (needsYouWords(state) !== null) return 'needs you';
  return fileHeld ? 'file waiting' : background;
}

/** The largest distance from the top of the window the chip may be given, in CSS pixels. */
export const CHIP_TOP_MAX = 400;

/** A chip's distance from the top as the chip takes it: a finite number from 0 to `CHIP_TOP_MAX`, else null (the usual place). */
export function chipTopFrom(x: unknown): number | null {
  return typeof x === 'number' && Number.isFinite(x) && x >= 0 && x <= CHIP_TOP_MAX ? x : null;
}

/** How many times per window the chip puts itself back after the page removed it. */
const REATTACH_LIMIT = 20;
const REATTACH_WINDOW_MS = 10_000;

/** A box in the window, in CSS pixels. */
type Box = Pick<DOMRect, 'left' | 'right' | 'top' | 'bottom'>;

/** The space between a notice of the site and the chip moved below it, in CSS pixels. */
export const CHIP_NOTICE_GAP = 8;
/** A notice taller than this is a page or a dialog, not a line at the top: the chip stays where it is. */
const NOTICE_MAX_HEIGHT = 200;
/** A site may slide its notice in: the place is read again after this. What a slow page draws later, `keepClear` sees. */
const PLACE_AGAIN_MS = 500;

/** The top that puts the chip just below a notice it would cover, or null: the chip stays in its own place. */
export function chipTopBelow(chip: Box, notice: Box): number | null {
  if (notice.bottom - notice.top > NOTICE_MAX_HEIGHT || notice.bottom <= notice.top) return null;
  if (notice.right <= chip.left || notice.left >= chip.right || notice.bottom <= chip.top || notice.top >= chip.bottom) return null;
  return chipTopFrom(Math.ceil(notice.bottom) + CHIP_NOTICE_GAP);
}

export interface ChipOptions {
  /** The extension URL of the chip's font; none in tests. */
  fontUrl?: string | undefined;
  /** The extension URLs of the Galamay mark at the chip's start; none in tests. */
  markUrls?: MarkUrls | undefined;
  /** CSS pixels from the top of the window, for a site whose own header would sit under the chip; none (or a value out of range): the usual place. */
  top?: number | undefined;
  /** What the site shows where the chip may sit (a notice, a button): looked up each time the chip is placed; where the chip would cover it, it moves just below it. */
  avoid?: (() => Element | null) | undefined;
}

export class StatusChip {
  private readonly win: Window & typeof globalThis;
  private readonly fontUrl: string | undefined;
  private readonly markUrls: MarkUrls | undefined;
  private readonly top: number | null;
  private host: HTMLElement | null = null;
  private chip: HTMLElement | null = null;
  private label: HTMLElement | null = null;
  private path: SVGPathElement | null = null;
  /** The live line after the word: what Galamay is doing now. */
  private live: HTMLElement | null = null;
  /** The slim line under the chip while a call runs. */
  private note: HTMLElement | null = null;
  private act: Activity | null = null;
  /** The background's word, and the word shown now (they differ while the site needs the user). */
  private background: ChipWord | null = null;
  private shown: ChipWord | null = null;
  /** The adapter's state on this page, as the page reports it. */
  private site: AdapterState | null = null;
  private fileHeld = false;
  private readonly avoid: (() => Element | null) | undefined;
  private again: ReturnType<typeof setTimeout> | null = null;
  /** The extension was reloaded, updated or removed under this page: only a reload of the page brings Galamay back. */
  private left = false;
  private watching = false;
  private fadeSeq = false;
  private readonly onMove = (e: PointerEvent): void => this.pointerAt(e.clientX, e.clientY);
  private readonly onFadeEnd = (): void => this.watch();
  private ticker: ReturnType<typeof setInterval> | null = null;
  private observer: MutationObserver | null = null;
  private fontAdded = false;
  private reattached = 0;
  private windowStart = 0;

  constructor(win: Window & typeof globalThis, options: ChipOptions = {}) {
    this.win = win;
    this.fontUrl = options.fontUrl;
    this.markUrls = options.markUrls;
    this.top = chipTopFrom(options.top);
    this.avoid = options.avoid;
  }

  /** Shows `word`. Returns false, and changes nothing, for anything that is not a chip word. */
  show(word: unknown): boolean {
    if (!isChipWord(word)) return false;
    this.background = word;
    this.ensure();
    this.paint();
    // The line may be the site's reason, which depends on the word shown.
    this.renderActivity();
    this.placeSoon();
    return true;
  }

  /**
   * The adapter's state on this page. While the site needs the user (a bot
   * check, a question, a message limit, a sign-in) the chip says `needs you`
   * and why, over idle, working and paused; when the state leaves those, the
   * background's word and line come back. Nothing shows before the
   * background has given a word.
   */
  siteState(state: AdapterState | null): void {
    this.site = state;
    if (this.background === null) return;
    this.paint();
    this.renderActivity();
    this.placeSoon();
  }

  /** Puts the chip in its place now, and again when the page has settled. */
  private placeSoon(): void {
    this.place();
    if (this.avoid === undefined) return;
    this.stopPlacing();
    this.again = setTimeout(() => this.place(), PLACE_AGAIN_MS);
  }

  private stopPlacing(): void {
    if (this.again !== null) clearTimeout(this.again);
    this.again = null;
  }

  /** Called every few seconds: a page may draw what the chip has to stay off, or take it away, at any time. */
  keepClear(): void {
    this.place();
  }

  /** The chip's own place, or just below what the site shows there (`avoid`). */
  private place(): void {
    const chip = this.chip;
    if (!chip || this.avoid === undefined) return;
    const other = this.avoid();
    // Measured in its own place, or a chip already moved would jump back.
    this.setTop(this.top === null ? '' : `${String(this.top)}px`);
    if (other === null) return;
    const below = chipTopBelow(chip.getBoundingClientRect(), other.getBoundingClientRect());
    if (below !== null) this.setTop(`${String(below)}px`);
  }

  private setTop(top: string): void {
    const style = this.chip?.style;
    if (!style || style.getPropertyValue('--gm-chip-top') === top) return;
    if (top === '') style.removeProperty('--gm-chip-top');
    else style.setProperty('--gm-chip-top', top);
  }

  /** A page file the user attached waits in the message box (or no longer does). Nothing shows before the background has given a word. */
  fileWaiting(on: boolean): void {
    this.fileHeld = on;
    if (this.background === null) return;
    this.paint();
    this.renderActivity();
  }

  /**
   * This page's copy of Galamay has lost its extension (reloaded, updated or
   * removed). Without a word the next message would go out without Galamay
   * unnoticed, so the chip stays and says what to do. Where Galamay was not
   * used, or had not shown yet, it goes.
   */
  extensionGone(): void {
    const was = this.background;
    if (was === null || was === 'off' || was === 'not in use') {
      this.dispose();
      return;
    }
    this.left = true;
    this.site = null;
    this.fileHeld = false;
    this.activity(null);
    this.show('not connected');
  }

  /** Draws the word and the line again: the language changed. */
  redraw(): void {
    if (this.chip !== null) this.chip.lang = language();
    this.paint();
    this.renderActivity();
  }

  private paint(): void {
    const bg = this.background;
    if (bg === null) return;
    const word = chipWordFor(bg, this.site, this.fileHeld);
    const look = CHIP_LOOK[word];
    if (this.label) this.label.textContent = trKey(CHIP_TEXT[word]);
    this.chip?.setAttribute('data-palette', look.palette);
    this.path?.setAttribute('d', CHIP_GLYPHS[look.glyph]);
    if (word !== this.shown) {
      this.shown = word;
      this.restartFade();
    }
  }

  /** Full strength again, and the fade starts over: the next animation name is a twin of this one, so no timer and no reflow. */
  private restartFade(): void {
    this.fadeSeq = !this.fadeSeq;
    this.chip?.setAttribute('data-fade', this.fadeSeq ? 'b' : 'a');
    this.chip?.removeAttribute('data-hover');
    this.unwatch();
  }

  /** The fade has finished: the pointer is watched until the word changes or the pointer comes over the chip. */
  private watch(): void {
    if (this.watching || this.chip?.hasAttribute('data-fade') !== true) return;
    this.watching = true;
    this.win.addEventListener('pointermove', this.onMove, { passive: true });
  }

  private unwatch(): void {
    if (!this.watching) return;
    this.watching = false;
    this.win.removeEventListener('pointermove', this.onMove);
  }

  /** Over the chip: full strength. Off it again: the fade starts over. A read of the chip's box only when the pointer is near the top. */
  private pointerAt(x: number, y: number): void {
    const chip = this.chip;
    if (!chip || y > CHIP_TOP_MAX + 80) return;
    const r = chip.getBoundingClientRect();
    const over = x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
    const on = chip.hasAttribute('data-hover');
    if (over && !on) chip.setAttribute('data-hover', '');
    if (!over && on) this.restartFade();
  }

  /**
   * What Galamay is doing now, after the word (null: nothing). A running
   * call's seconds tick here, once a second. While a call runs, a slim line
   * under the chip says the user can wait or send a message. Both let every
   * click through: the user's typing is never in their way.
   */
  activity(a: Activity | null): void {
    this.act = a;
    if (a === null && this.host === null) return;
    this.ensure();
    this.renderActivity();
    const tick = ticks(a);
    if (tick && this.ticker === null) this.ticker = setInterval(() => this.renderActivity(), 1000);
    if (!tick && this.ticker !== null) {
      clearInterval(this.ticker);
      this.ticker = null;
    }
  }

  private renderActivity(): void {
    // The site needs the user, or a page file waits: that reason, in place of what the background sent.
    const need = this.background === null ? null : this.left ? RELOAD_WORDS : this.shown === 'needs you' ? needsYouWords(this.site) : this.shown === 'file waiting' && this.fileHeld ? FILE_WAITING_WORDS : null;
    const a = this.act;
    if (this.live) {
      this.live.hidden = need === null && a === null;
      this.live.textContent = need !== null ? trKey(need) : a === null ? '' : activityText(a, Date.now());
    }
    if (this.note) {
      // Only while a call runs (and the site does not wait for the user); otherwise it holds no text at all.
      const shown = need === null && a?.kind === 'running';
      this.note.hidden = !shown;
      this.note.textContent = shown ? trKey(STILL_WORKING) : '';
    }
  }

  dispose(): void {
    if (this.ticker !== null) clearInterval(this.ticker);
    this.ticker = null;
    this.stopPlacing();
    this.observer?.disconnect();
    this.observer = null;
    this.unwatch();
    this.host?.remove();
    this.host = null;
    this.live = null;
    this.note = null;
    this.chip = null;
    this.label = null;
    this.path = null;
  }

  /** Registers the chip's font with the page's font set, once, under the chip's own family name. */
  private addFont(): void {
    if (this.fontAdded || !this.fontUrl || typeof this.win.FontFace !== 'function') return;
    this.fontAdded = true;
    try {
      const face = new this.win.FontFace(CHIP_FONT_FAMILY, `url("${this.fontUrl}") format("woff2")`, {
        weight: '200 800',
        style: 'normal',
        display: 'swap',
      });
      this.win.document.fonts.add(face);
      face.load().catch(() => undefined);
    } catch {
      // The system face is used instead.
    }
  }

  private ensure(): void {
    const doc = this.win.document;
    if (!this.host) {
      this.addFont();
      const host = doc.createElement('div');
      const root = host.attachShadow({ mode: 'closed' });
      try {
        // A constructed sheet is not subject to the page's style-src policy.
        const sheet = new this.win.CSSStyleSheet();
        sheet.replaceSync(chipStyles());
        root.adoptedStyleSheets = [sheet];
      } catch {
        const style = doc.createElement('style');
        style.textContent = chipStyles();
        root.append(style);
      }
      const chip = doc.createElement('span');
      chip.className = 'chip';
      chip.lang = language();
      chip.setAttribute('role', 'status');
      // Through the style object, which a page's style policy does not block; chip.css reads it for `top`.
      if (this.top !== null) chip.style.setProperty('--gm-chip-top', `${String(this.top)}px`);
      const svg = doc.createElementNS(SVG_NS, 'svg');
      svg.setAttribute('class', 'glyph');
      svg.setAttribute('width', '16');
      svg.setAttribute('height', '16');
      svg.setAttribute('viewBox', '0 0 24 24');
      svg.setAttribute('aria-hidden', 'true');
      svg.setAttribute('focusable', 'false');
      const path = doc.createElementNS(SVG_NS, 'path');
      path.setAttribute('fill', 'currentColor');
      svg.append(path);
      const label = doc.createElement('span');
      label.className = 'word';
      if (this.markUrls) chip.append(markImage(doc, this.markUrls));
      const live = doc.createElement('span');
      live.className = 'live';
      // The seconds change every second: read out when the line changes, not on every tick.
      live.setAttribute('aria-live', 'off');
      live.hidden = true;
      const note = doc.createElement('span');
      note.className = 'note';
      note.hidden = true;
      // Inside the chip, so it takes the chip's tokens; placed under it.
      chip.append(svg, label, live, note);
      // The fade (chip.css) ends here; the end of the one for the chip itself, not of a child's.
      chip.addEventListener('animationend', (e) => {
        if (e.target === chip) this.onFadeEnd();
      });
      root.append(chip);
      this.live = live;
      this.note = note;
      this.host = host;
      this.chip = chip;
      this.label = label;
      this.path = path;
      this.observer = new this.win.MutationObserver(() => this.attach());
      this.observer.observe(doc, { childList: true, subtree: false });
      this.observer.observe(doc.documentElement, { childList: true, subtree: false });
    }
    this.attach();
  }

  /** Puts the host back at the end of <html> if the page moved or removed it. */
  private attach(): void {
    const host = this.host;
    const html = this.win.document.documentElement;
    if (!host || host.parentNode === html) return;
    const now = Date.now();
    if (now - this.windowStart > REATTACH_WINDOW_MS) {
      this.windowStart = now;
      this.reattached = 0;
    }
    if (this.reattached >= REATTACH_LIMIT) return;
    this.reattached++;
    html.append(host);
  }
}
