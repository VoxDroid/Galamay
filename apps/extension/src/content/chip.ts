/**
 * A small status chip on the chat page: a glyph and a word or two (idle,
 * working, needs approval, paused, not sent) and nothing else.
 *
 * It sits in a closed shadow root, so page scripts get `null` from
 * `shadowRoot` and page styles cannot reach inside; its own styles are
 * scoped to that root and cannot reach the page. The only text it can ever
 * hold is one of `CHIP_WORDS`; anything else is refused. No local content
 * (cards, previews, file names, results) ever goes into it.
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
import { activityText, STILL_WORKING, ticks, type Activity } from '../shared/activity.ts';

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
};

/** The largest distance from the top of the window the chip may be given, in CSS pixels. */
export const CHIP_TOP_MAX = 400;

/** A chip's distance from the top as the chip takes it: a finite number from 0 to `CHIP_TOP_MAX`, else null (the usual place). */
export function chipTopFrom(x: unknown): number | null {
  return typeof x === 'number' && Number.isFinite(x) && x >= 0 && x <= CHIP_TOP_MAX ? x : null;
}

/** How many times per window the chip puts itself back after the page removed it. */
const REATTACH_LIMIT = 20;
const REATTACH_WINDOW_MS = 10_000;

export interface ChipOptions {
  /** The extension URL of the chip's font; none in tests. */
  fontUrl?: string | undefined;
  /** The extension URLs of the Galamay mark at the chip's start; none in tests. */
  markUrls?: MarkUrls | undefined;
  /** CSS pixels from the top of the window, for a site whose own header would sit under the chip; none (or a value out of range): the usual place. */
  top?: number | undefined;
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
  }

  /** Shows `word`. Returns false, and changes nothing, for anything that is not a chip word. */
  show(word: unknown): boolean {
    if (!isChipWord(word)) return false;
    this.ensure();
    const look = CHIP_LOOK[word];
    if (this.label) this.label.textContent = word;
    this.chip?.setAttribute('data-palette', look.palette);
    this.path?.setAttribute('d', CHIP_GLYPHS[look.glyph]);
    return true;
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
    const a = this.act;
    if (this.live) {
      this.live.hidden = a === null;
      this.live.textContent = a === null ? '' : activityText(a, Date.now());
    }
    if (this.note) {
      // Only while a call runs; otherwise it holds no text at all.
      const shown = a?.kind === 'running';
      this.note.hidden = !shown;
      this.note.textContent = shown ? STILL_WORKING : '';
    }
  }

  dispose(): void {
    if (this.ticker !== null) clearInterval(this.ticker);
    this.ticker = null;
    this.observer?.disconnect();
    this.observer = null;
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
