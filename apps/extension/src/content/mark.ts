/**
 * The Galamay mark at the start of the chips Galamay puts in a chat page:
 * the app icon (design/icon) at 16 px, and at 32 px for dense screens, loaded
 * from the extension. Its box is fixed, so nothing moves when it loads, and
 * its text alternative is empty: the chip's words already say Galamay.
 */
export interface MarkUrls {
  x1: string;
  x2: string;
}

export function markImage(doc: Document, urls: MarkUrls): HTMLImageElement {
  const img = doc.createElement('img');
  img.className = 'mark';
  img.alt = '';
  img.width = 16;
  img.height = 16;
  img.decoding = 'async';
  img.draggable = false;
  img.setAttribute('aria-hidden', 'true');
  img.src = urls.x1;
  img.srcset = `${urls.x1} 1x, ${urls.x2} 2x`;
  return img;
}
