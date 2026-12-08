/**
 * A small status chip on the chat page: one word (idle, working, needs
 * approval, paused) and nothing else.
 *
 * It sits in a closed shadow root, so page scripts get `null` from
 * `shadowRoot` and page styles cannot reach inside. The only text it can
 * ever hold is one of `CHIP_WORDS`; anything else is refused. No local
 * content (cards, previews, file names, results) ever goes into it.
 */
import tokens from '../ui/tokens.css?inline';
import chipCss from './chip.css?inline';
import { CHIP_WORDS, type ChipWord } from '../shared/internal.ts';

/** Tokens normally sit on :root; here they go on the chip itself, out of the page's reach. */
export function chipStyles(): string {
  return `${tokens.replace(/:root\b/g, '.chip')}\n${chipCss}`;
}

export function isChipWord(x: unknown): x is ChipWord {
  return typeof x === 'string' && (CHIP_WORDS as readonly string[]).includes(x);
}

/** How many times per window the chip puts itself back after the page removed it. */
const REATTACH_LIMIT = 20;
const REATTACH_WINDOW_MS = 10_000;

export class StatusChip {
  private readonly win: Window & typeof globalThis;
  private host: HTMLElement | null = null;
  private label: HTMLElement | null = null;
  private observer: MutationObserver | null = null;
  private reattached = 0;
  private windowStart = 0;

  constructor(win: Window & typeof globalThis) {
    this.win = win;
  }

  /** Shows `word`. Returns false, and changes nothing, for anything that is not a chip word. */
  show(word: unknown): boolean {
    if (!isChipWord(word)) return false;
    this.ensure();
    if (this.label) this.label.textContent = word;
    return true;
  }

  dispose(): void {
    this.observer?.disconnect();
    this.observer = null;
    this.host?.remove();
    this.host = null;
    this.label = null;
  }

  private ensure(): void {
    const doc = this.win.document;
    if (!this.host) {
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
      const label = doc.createElement('span');
      label.className = 'chip';
      label.setAttribute('role', 'status');
      root.append(label);
      this.host = host;
      this.label = label;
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
