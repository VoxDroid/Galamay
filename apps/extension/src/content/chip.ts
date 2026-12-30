/**
 * A small status chip on the chat page: the Galamay mark alone while nothing
 * goes on, else a glyph and a word or two (working, needs approval, paused,
 * done, failed, not sent, needs you, file waiting). Hidden while Galamay is off.
 *
 * It sits in a closed shadow root, so page scripts get `null` from
 * `shadowRoot` and page styles cannot reach inside; its own styles are
 * scoped to that root and cannot reach the page. The only text it can ever
 * hold is one of `CHIP_WORDS`, the counts of the to-do list ("3 of 7", never
 * an item's words), and a line from the background's activity (a tool's
 * words, counts and seconds) or, when the site needs the user, one of
 * `NEEDS_YOU_WORDS`, or, while a page file waits, `FILE_WAITING_WORDS`, or,
 * while the app is not there, the one thing to do about it, or,
 * once the extension is gone from the page, `RELOAD_WORDS`; anything else is
 * refused. No local content (cards, previews, file names, results) ever goes
 * into it.
 *
 * It is the only part of the page Galamay takes the pointer for. A click on
 * it opens the side panel (in Firefox it says to click the toolbar button),
 * and while a task goes on a Stop button stops this tab's task. Only the
 * user's own clicks count (`isTrusted`, the primary button): a page script
 * cannot reach the buttons, and an event it makes is refused.
 *
 * The chip fades after a few seconds with no change of its word, so text
 * under it shows a little more. The fade is a CSS animation: a change of
 * word starts it again by switching to a twin of it (`data-fade`), with no
 * timer and no layout read; the pointer or the keyboard on it brings it back.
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
import { CHIP_WORDS, type ChipNeed, type ChipWord, type TodoCount } from '../shared/internal.ts';
import { markImage, type MarkUrls } from './mark.ts';
import { activityText, CLICK_ICON_WORDS, FILE_WAITING_WORDS, needsYouWords, OPEN_APP_WORDS, PAIR_WORDS, RELOAD_WORDS, ticks, UPDATE_WORDS, type Activity } from '../shared/activity.ts';
import type { AdapterState } from '../shared/protocol.ts';
import { language, tr, trKey, trMark, type Key } from '../generated/i18n/tr.ts';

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
  // The chip has no palette of its own for done: the look of idle, with the done mark.
  done: { palette: 'waiting', glyph: 'done' },
  failed: { palette: 'failed', glyph: 'failed' },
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
  done: trMark('done'),
  failed: trMark('failed'),
};

/** The words `needs you` and `file waiting` take the place of: while the site needs the user, they show nothing the user must know more. The rest (approval, not sent, off, not in use) stay. */
const GIVES_WAY: ReadonlySet<ChipWord> = new Set<ChipWord>(['idle', 'working', 'paused', 'done', 'failed']);

/** The background's words while a task goes on: the chip then has a Stop button. */
const LIVE_TASK: ReadonlySet<ChipWord> = new Set<ChipWord>(['working', 'needs approval', 'paused']);

/** How long a click says where the panel is, in Firefox. */
export const HINT_MS = 6000;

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
  /** The user clicked the chip: opens the side panel. Absent where no page can (Firefox): the chip then says to click the toolbar button. */
  onOpen?: (() => void) | undefined;
  /** The user pressed Stop on the chip. */
  onStop?: (() => void) | undefined;
  /** Whether an event is the user's own; tests stand in for the browser's flag. */
  isTrusted?: ((e: Event) => boolean) | undefined;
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
  /** The counts of the to-do list, after the word. */
  private counted: HTMLElement | null = null;
  /** The live line after the word: what Galamay is doing now. */
  private live: HTMLElement | null = null;
  private open: HTMLButtonElement | null = null;
  private stop: HTMLButtonElement | null = null;
  private count: TodoCount | null = null;
  /** What `not connected` asks of the user when that is not to open the app. */
  private asks: ChipNeed | null = null;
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
  private fadeSeq = false;
  private readonly onOpen: (() => void) | undefined;
  private readonly onStop: (() => void) | undefined;
  private readonly trusted: (e: Event) => boolean;
  /** Where the panel cannot be opened from here: how long the chip says so. */
  private hint: ReturnType<typeof setTimeout> | null = null;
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
    this.onOpen = options.onOpen;
    this.onStop = options.onStop;
    this.trusted = options.isTrusted ?? ((e) => e.isTrusted);
  }

  /** Shows `word`, with the to-do counts when there are any. Returns false, and changes nothing, for anything that is not a chip word. */
  show(word: unknown, count: TodoCount | null = null, asks: ChipNeed | null = null): boolean {
    if (!isChipWord(word)) return false;
    this.background = word;
    this.count = count;
    this.asks = asks;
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
    this.count = null;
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
    if (this.chip) {
      // At rest the mark alone; the word stays for a screen reader.
      this.chip.toggleAttribute('data-rest', word === 'idle');
      this.chip.hidden = word === 'off';
    }
    if (this.counted) {
      const c = this.count;
      this.counted.hidden = c === null;
      this.counted.textContent = c === null ? '' : tr('{done} of {total}', { done: c.done, total: c.total });
    }
    if (this.stop) {
      this.stop.textContent = tr('Stop');
      this.stop.hidden = this.left || !LIVE_TASK.has(bg);
    }
    if (this.open) this.open.title = this.onOpen === undefined ? trKey(CLICK_ICON_WORDS) : tr('Open the Galamay side panel');
    if (word !== this.shown) {
      this.shown = word;
      this.restartFade();
    }
  }

  /** Full strength again, and the fade starts over: the next animation name is a twin of this one, so no timer and no reflow. */
  private restartFade(): void {
    this.fadeSeq = !this.fadeSeq;
    this.chip?.setAttribute('data-fade', this.fadeSeq ? 'b' : 'a');
  }

  /** A click on the chip or its Stop: only the user's own, with the primary button, counts. */
  private clicked(e: MouseEvent, what: 'open' | 'stop'): void {
    e.preventDefault();
    if (!this.trusted(e) || e.button !== 0) return;
    if (what === 'stop') {
      this.onStop?.();
      return;
    }
    if (this.onOpen !== undefined) {
      this.onOpen();
      return;
    }
    this.stopHint();
    this.hint = setTimeout(() => {
      this.hint = null;
      this.renderActivity();
    }, HINT_MS);
    this.renderActivity();
  }

  private stopHint(): void {
    if (this.hint !== null) clearTimeout(this.hint);
    this.hint = null;
  }

  /** What Galamay is doing now, after the word (null: nothing). A running call's seconds tick here, once a second. */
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

  /** The reason the chip gives by itself, in place of the background's line: the user has something to do. */
  private need(): Key | null {
    if (this.left) return RELOAD_WORDS;
    if (this.shown === 'needs you') return needsYouWords(this.site);
    if (this.shown === 'file waiting' && this.fileHeld) return FILE_WAITING_WORDS;
    if (this.shown !== 'not connected') return null;
    return this.asks === 'pair' ? PAIR_WORDS : this.asks === 'update' ? UPDATE_WORDS : OPEN_APP_WORDS;
  }

  private renderActivity(): void {
    const need = this.need();
    const said = this.hint !== null ? CLICK_ICON_WORDS : need;
    const a = this.act;
    if (this.live) {
      this.live.hidden = said === null && a === null;
      this.live.textContent = said !== null ? trKey(said) : a === null ? '' : activityText(a, Date.now());
    }
  }

  dispose(): void {
    if (this.ticker !== null) clearInterval(this.ticker);
    this.ticker = null;
    this.stopPlacing();
    this.stopHint();
    this.observer?.disconnect();
    this.observer = null;
    this.host?.remove();
    this.host = null;
    this.live = null;
    this.counted = null;
    this.open = null;
    this.stop = null;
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
      const chip = doc.createElement('div');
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
      const open = doc.createElement('button');
      open.type = 'button';
      open.className = 'open';
      // The name of the button: a screen reader hears it before the word.
      const name = doc.createElement('span');
      name.className = 'name';
      // i18n: same
      name.textContent = 'Galamay ';
      const label = doc.createElement('span');
      label.className = 'word';
      const counted = doc.createElement('span');
      counted.className = 'count';
      counted.hidden = true;
      if (this.markUrls) open.append(markImage(doc, this.markUrls));
      const live = doc.createElement('span');
      live.className = 'live';
      // The seconds change every second: read out when the line changes, not on every tick.
      live.setAttribute('aria-live', 'off');
      live.hidden = true;
      open.append(svg, name, label, counted, live);
      const stop = doc.createElement('button');
      stop.type = 'button';
      stop.className = 'stop';
      stop.hidden = true;
      chip.append(open, stop);
      open.addEventListener('click', (e) => this.clicked(e, 'open'));
      stop.addEventListener('click', (e) => this.clicked(e, 'stop'));
      // The chip is Galamay's: the site's own handlers do not see what is done on it, and the
      // focus stays where the user is typing.
      for (const type of ['click', 'dblclick', 'mouseup', 'pointerdown', 'pointerup', 'keydown', 'keyup', 'keypress']) {
        chip.addEventListener(type, (e) => e.stopPropagation());
      }
      chip.addEventListener('mousedown', (e) => {
        e.preventDefault();
        e.stopPropagation();
      });
      root.append(chip);
      this.live = live;
      this.counted = counted;
      this.open = open;
      this.stop = stop;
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
