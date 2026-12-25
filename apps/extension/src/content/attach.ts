/**
 * The generic attach chain: how Galamay puts files into a chat site's
 * composer when the site's spec has no recorded way, or the recorded way did
 * not work. Three ways, each tried once, in order:
 *
 * 1. The site's own file input (in the composer's form or near it, then
 *    anywhere in the page), chosen by its `accept`; its files are set and
 *    `input` and `change` fired. The site's attach button is never clicked:
 *    it opens the system file dialog, which no page script can answer.
 * 2. A paste on the composer whose clipboard holds the files.
 * 3. A drop on the composer (and on its form when nothing took the first).
 *
 * A way counts only when, within a bound that grows with the file's size,
 * every file shows up next to the composer (an element naming it, or a new
 * image preview for an image), no error naming a file or saying it is too
 * large, not supported or needs sign-in or a plan appears, any upload
 * progress shown has ended, and the composer's text was left alone. What a
 * failed way added is taken out again. Nothing here sends anything.
 */

export type AttachWay = 'input' | 'paste' | 'drop';

/** What the chain needs from the page around it. */
export interface AttachEnv {
  win: Window & typeof globalThis;
  /** The composer now (a site may replace the element). */
  composer(): Element | null;
  /** The composer's text, as the adapter reads it. */
  readComposer(): string;
  /** Empties the composer again (it was empty before the files). */
  clearComposer(): Promise<unknown>;
  visible(el: Element): boolean;
  /** Presses a control through the adapter's one place for pressing, which refuses what the spec says is never pressed. */
  press?(el: HTMLElement): boolean;
  /** Where the site's own parts are looked for beyond the composer: the page shown now, else the document. */
  root?(): ParentNode;
  /** The page went on to another chat: nothing more is put in, and only what names one of the files is taken out. */
  gone?(): boolean;
}

export interface AttachTimes {
  /** A way that changed nothing near the composer in this long had no effect. */
  noEffectMs: number;
  /** The bound for one file, plus `perMiBMs` for each MiB of it. */
  perFileMs: number;
  perMiBMs: number;
  /** How often the page is looked at. */
  pollMs: number;
  /** How long a site may take to put the files into the message box of the chat that was opened meanwhile. */
  followMs?: number;
}

export const ATTACH_TIMES: AttachTimes = { noEffectMs: 3000, perFileMs: 15_000, perMiBMs: 3000, pollMs: 100, followMs: 5000 };

export type AttachOutcome =
  | { ok: true; via: AttachWay; remove: () => Promise<void> }
  | { ok: false; tried: AttachWay[]; refusal: string | null };

/** The ways in words, for the answer to the app. */
export const WAY_WORDS: Record<AttachWay, string> = { input: 'the file input', paste: 'paste', drop: 'drop' };

/** A toast or alert that turns a file down. */
const REFUSAL = /too (?:large|big)|exceed|not supported|unsupported|file type|sign ?in|log ?in|upgrade|subscri|\bplans?\b|limit/i;
const TOAST = '[role="alert"], [role="alertdialog"], [role="status"], [aria-live="assertive"], [aria-live="polite"], [class*="toast" i], [class*="snackbar" i], [data-sonner-toast]';
/** What only tells how far the site is, for a screen reader: "Processing shapes-1.png" (ChatGPT, read live on 2026-12-25). */
const STATUS = '[role="status"], [aria-live="polite"]';
/** A remove control's name or text; the two marks are a multiplication sign and a ballot x, as escapes. */
const REMOVE = new RegExp('remove|delete|clear|discard|close|\\u00d7|\\u2715', 'i');
const IMAGE_EXT = /\.(?:png|jpe?g|gif|webp|bmp|svg|avif|heic)$/i;

const isImage = (f: File): boolean => f.type.startsWith('image/') || IMAGE_EXT.test(f.name);
const baseName = (name: string): string => name.replace(/\.[^.]+$/, '');

/** Whether a file input's `accept` admits the file. Empty admits all. */
export function accepts(input: HTMLInputElement, f: File): boolean {
  const tokens = input.accept
    .split(',')
    .map((t) => t.trim().toLowerCase())
    .filter((t) => t !== '');
  if (tokens.length === 0) return true;
  const type = f.type.toLowerCase();
  const name = f.name.toLowerCase();
  return tokens.some((t) => (t.startsWith('.') ? name.endsWith(t) : t.endsWith('/*') ? type.startsWith(t.slice(0, -1)) : type === t));
}

/** The composer's form, or the nearest container a few levels up: where a taken file shows. */
function scopeOf(composer: Element): Element {
  const form = composer.closest('form');
  if (form) return form;
  let el: Element = composer;
  for (let i = 0; i < 4 && el.parentElement && el.parentElement !== el.ownerDocument.body; i++) el = el.parentElement;
  return el;
}

/** Files in a transfer the page reads: the browser's own, or a stand-in where there is none (tests). */
function transfer(win: Window & typeof globalThis, files: readonly File[]): DataTransfer {
  if (typeof win.DataTransfer === 'function') {
    const dt = new win.DataTransfer();
    for (const f of files) dt.items.add(f);
    return dt;
  }
  return { files, types: ['Files'], items: files } as unknown as DataTransfer;
}

function event(win: Window & typeof globalThis, kind: 'paste' | 'dragenter' | 'dragover' | 'drop', dt: DataTransfer): Event {
  const init = { bubbles: true, cancelable: true, composed: true };
  if (kind === 'paste' && typeof win.ClipboardEvent === 'function') {
    const ev = new win.ClipboardEvent(kind, { ...init, clipboardData: dt });
    if (ev.clipboardData) return ev;
  }
  if (kind !== 'paste' && typeof win.DragEvent === 'function') {
    const ev = new win.DragEvent(kind, { ...init, dataTransfer: dt });
    if (ev.dataTransfer) return ev;
  }
  const ev = new win.Event(kind, init);
  Object.defineProperty(ev, kind === 'paste' ? 'clipboardData' : 'dataTransfer', { value: dt });
  return ev;
}

/** The site's file input that takes every file: near the composer first, then anywhere in `root` (the document by default). */
export function pickInput(win: Window & typeof globalThis, composer: Element, files: readonly File[], root?: ParentNode): HTMLInputElement | null {
  const near = Array.from(scopeOf(composer).querySelectorAll('input[type="file" i]'));
  const all = Array.from((root ?? win.document).querySelectorAll('input[type="file" i]'));
  for (const el of [...near, ...all.filter((e) => !near.includes(e))]) {
    if (!(el instanceof win.HTMLInputElement) || el.disabled) continue;
    if (files.length > 1 && !el.multiple) continue;
    if (files.every((f) => accepts(el, f))) return el;
  }
  return null;
}

/** What is near the composer and in the page's toasts, to tell what a way changed. */
interface Seen {
  /** For each file, how many elements near the composer name it. */
  mentions: Array<{ file: File; times: number }>;
  previews: number;
  toasts: Set<string>;
  text: string;
}

export async function attachGeneric(env: AttachEnv, files: readonly File[], times: AttachTimes = ATTACH_TIMES): Promise<AttachOutcome> {
  const tried: AttachWay[] = [];
  const doc = env.win.document;
  const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));
  const bound = files.reduce((t, f) => t + times.perFileMs + Math.ceil(f.size / (1024 * 1024)) * times.perMiBMs, 0);

  const inComposer = (el: Node): boolean => {
    const c = env.composer();
    return c !== null && (c === el || c.contains(el));
  };
  const names = (f: File): string[] => {
    const b = baseName(f.name);
    return (b.length >= 3 && b !== f.name ? [f.name, b] : [f.name]).map((s) => s.toLowerCase());
  };
  /** Elements near the composer, outside it, that name the file. */
  const naming = (scope: Element, f: File): Element[] => {
    const want = names(f);
    return Array.from(scope.querySelectorAll('*')).filter((el) => {
      if (inComposer(el) || el instanceof env.win.HTMLInputElement || !env.visible(el)) return false;
      const attrs = ['title', 'aria-label', 'alt', 'data-filename', 'data-name']
        .map((a) => el.getAttribute(a) ?? '')
        .join(' ')
        .toLowerCase();
      const own = el.childElementCount === 0 ? el.textContent.toLowerCase() : '';
      return want.some((n) => attrs.includes(n) || own.includes(n));
    });
  };
  const previews = (scope: Element): Element[] =>
    Array.from(scope.querySelectorAll('img[src^="blob:"], img[src^="data:"]')).filter((el) => !inComposer(el) && env.visible(el));
  const toasts = (): Element[] => Array.from(doc.querySelectorAll(TOAST)).filter((el) => !inComposer(el) && env.visible(el));
  const look = (scope: Element): Seen => ({
    mentions: files.map((file) => ({ file, times: naming(scope, file).length })),
    previews: previews(scope).length,
    toasts: new Set(toasts().map((t) => t.textContent.trim())),
    text: env.readComposer(),
  });
  /** A new toast that turns a file down, in its own words (cut). One that names a file counts as such, unless it is a status line. */
  const refusal = (before: Seen): string | null => {
    for (const t of toasts()) {
      const text = t.textContent.replace(/\s+/g, ' ').trim();
      if (text === '' || before.toasts.has(t.textContent.trim())) continue;
      const low = text.toLowerCase();
      if (REFUSAL.test(text) || (!t.matches(STATUS) && files.some((f) => names(f).some((n) => low.includes(n))))) return text.length > 160 ? `${text.slice(0, 159)}…` : text;
    }
    return null;
  };
  const taken = (scope: Element, before: Seen): boolean => {
    let unnamedImages = 0;
    for (const { file, times } of before.mentions) {
      if (naming(scope, file).length > times) continue;
      if (!isImage(file)) return false;
      unnamedImages++;
    }
    return previews(scope).length - before.previews >= unnamedImages;
  };
  const uploading = (scope: Element): boolean =>
    Array.from(scope.querySelectorAll('[role="progressbar"], progress')).some((el) => !inComposer(el) && env.visible(el));
  /** Takes out what a way added: the site's remove control on each new file element, and any typed text. */
  const removeAdded = async (scope: Element, before: Seen): Promise<void> => {
    const clicked = new Set<Element>();
    const elsewhere = env.gone?.() === true;
    // Image previews are looked at only when an image was attached: others there are not of this attempt.
    const added = [...files.flatMap((f) => naming(scope, f)), ...(files.some(isImage) && !elsewhere ? previews(scope) : [])];
    for (const el of added) {
      let box: Element | null = el;
      for (let up = 0; up < 4 && box && box !== scope; up++, box = box.parentElement) {
        const btn = Array.from(box.querySelectorAll('button, [role="button"]')).find(
          (b) => !inComposer(b) && REMOVE.test(`${b.getAttribute('aria-label') ?? ''} ${b.getAttribute('title') ?? ''} ${b.textContent}`),
        );
        if (btn instanceof env.win.HTMLElement) {
          if (!clicked.has(btn)) {
            if (env.press) env.press(btn);
            else btn.click();
          }
          clicked.add(btn);
          break;
        }
      }
    }
    if (clicked.size > 0) await sleep(times.pollMs * 3);
    if (!elsewhere && env.readComposer() !== before.text) await env.clearComposer();
  };

  const gone = (): boolean => env.gone?.() === true;
  for (const way of ['input', 'paste', 'drop'] as const) {
    if (gone()) break;
    const composer = env.composer();
    if (!composer) break;
    const scope = scopeOf(composer);
    const dt = transfer(env.win, files);
    let input: HTMLInputElement | null = null;
    if (way === 'input') {
      input = pickInput(env.win, composer, files, env.root?.());
      if (!input) continue;
    }
    const before = look(scope);
    const seen = { changed: false };
    const watch = new env.win.MutationObserver((records) => {
      if (records.some((r) => !inComposer(r.target))) seen.changed = true;
    });
    watch.observe(scope, { subtree: true, childList: true, attributes: true, characterData: true });
    const toastWatch = new env.win.MutationObserver(() => (seen.changed = true));
    toastWatch.observe(doc.body, { childList: true });
    tried.push(way);
    if (input) {
      try {
        input.files = dt.files;
      } catch {
        // The browser refused the list: nothing was set.
      }
      input.dispatchEvent(new env.win.Event('input', { bubbles: true }));
      input.dispatchEvent(new env.win.Event('change', { bubbles: true }));
    } else if (way === 'paste') {
      composer.dispatchEvent(event(env.win, 'paste', dt));
    } else {
      const targets = [composer, composer.closest('form')].filter((t): t is Element => t !== null);
      for (const [i, target] of targets.entries()) {
        target.dispatchEvent(event(env.win, 'dragenter', dt));
        target.dispatchEvent(event(env.win, 'dragover', dt));
        const drop = event(env.win, 'drop', dt);
        target.dispatchEvent(drop);
        // The form only when nothing on the composer took the drop.
        if (drop.defaultPrevented || i === targets.length - 1) break;
      }
    }

    const start = Date.now();
    let result: 'taken' | 'refused' | 'typed' | 'none' = 'none';
    let said: string | null;
    for (;;) {
      if (gone()) {
        watch.disconnect();
        toastWatch.disconnect();
        const until = Date.now() + (times.followMs ?? 0);
        const named = (): boolean => {
          const box = env.composer();
          return box !== null && files.some((f) => naming(scopeOf(box), f).length > 0);
        };
        while (!named() && Date.now() < until) await sleep(times.pollMs);
        const now = env.composer();
        if (now !== null) await removeAdded(scopeOf(now), before);
        return { ok: false, tried, refusal: null };
      }
      said = refusal(before);
      if (said !== null) {
        result = 'refused';
        break;
      }
      if (env.readComposer() !== before.text) {
        // The site typed something (a file name, a path) instead of taking the file.
        result = 'typed';
        break;
      }
      if (taken(scope, before) && !uploading(scope)) {
        result = 'taken';
        break;
      }
      const spent = Date.now() - start;
      if ((!seen.changed && spent >= times.noEffectMs) || spent >= bound) break;
      await sleep(times.pollMs);
    }
    watch.disconnect();
    toastWatch.disconnect();
    if (result === 'taken') {
      const remove = (): Promise<void> => {
        // The page may have drawn its message box again meanwhile.
        const now = env.composer();
        return removeAdded(now === null ? scope : scopeOf(now), before);
      };
      return { ok: true, via: way, remove };
    }
    await removeAdded(scope, before);
    if (input) {
      try {
        input.value = '';
      } catch {
        // Left as it is.
      }
    }
    if (result === 'refused') return { ok: false, tried, refusal: said };
  }
  return { ok: false, tried, refusal: null };
}
