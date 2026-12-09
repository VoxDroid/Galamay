/**
 * Where the build puts the design assets (scripts/sync-assets.ts copies them
 * from design/). Paths are relative to the extension root.
 */

/**
 * The text face the in-page chips' words are set in, loaded from the
 * extension. With the mark below, the only web accessible resources, and
 * only for the build's provider origins.
 */
export const CHIP_FONT_PATH = 'fonts/atkinson-hyperlegible-next/AtkinsonHyperlegibleNext-VF.woff2';

/** The family name the chip registers its font under, apart from any name a page uses. */
export const CHIP_FONT_FAMILY = 'Galamay Chip Text';

export function iconPath(size: 16 | 32 | 48 | 64 | 128): string {
  return `icons/galamay-${String(size)}.png`;
}

/** The Galamay mark at the start of the chips in a chat page: the app icon at 16 px, and 32 px for dense screens. */
export const CHIP_MARK_PATHS = { x1: iconPath(16), x2: iconPath(32) } as const;

/** Every file a page of a supported site may load from the extension, under a URL that changes every browser session. */
export const PAGE_RESOURCES: readonly string[] = [CHIP_FONT_PATH, CHIP_MARK_PATHS.x1, CHIP_MARK_PATHS.x2];
