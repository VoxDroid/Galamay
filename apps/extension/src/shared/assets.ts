/**
 * Where the build puts the design assets (scripts/sync-assets.ts copies them
 * from design/). Paths are relative to the extension root.
 */

/**
 * The one file the in-page chip loads from the extension: the text face,
 * which the chip's word is set in. It is the only web accessible resource,
 * and only for the build's provider origins.
 */
export const CHIP_FONT_PATH = 'fonts/atkinson-hyperlegible-next/AtkinsonHyperlegibleNext-VF.woff2';

/** The family name the chip registers its font under, apart from any name a page uses. */
export const CHIP_FONT_FAMILY = 'Galamay Chip Text';

export function iconPath(size: 16 | 32 | 48 | 64 | 128): string {
  return `icons/galamay-${String(size)}.png`;
}
