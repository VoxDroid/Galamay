// Where every page is found: the menu's places, the pages behind them, and
// the six rows of Settings.
import type { GlyphName } from '../generated/glyphs.ts';
import { tr } from '../generated/i18n/tr.ts';
import type { ApprovalMode } from './types.ts';
import type { Screen } from './state.svelte.ts';

export interface Place {
  id: Screen;
  label: string;
  glyph: GlyphName;
}

export interface Row extends Place {
  detail: string;
}

const APPROVALS: Place = { id: 'approvals', label: tr('Approvals'), glyph: 'needs-approval' };

/** The menu, top to bottom. */
const MENU: readonly Place[] = [
  { id: 'status', label: tr('Home'), glyph: 'home' },
  { id: 'processes', label: tr('Running'), glyph: 'running' },
  { id: 'history', label: tr('History'), glyph: 'history' },
  { id: 'folders', label: tr('Folders'), glyph: 'folder' },
  { id: 'servers', label: tr('Tools'), glyph: 'tools' },
  { id: 'settings', label: tr('Settings'), glyph: 'settings' },
];

/**
 * The places shown now. While nothing asks, Approvals would be a page that is always empty: Home, the
 * bar over the page and the arm lead there on the rare day something does ask.
 */
export function menuFor(mode: ApprovalMode | null, screen: Screen): readonly Place[] {
  if (mode === 'bypass' && screen !== 'approvals') return MENU;
  return [...MENU.slice(0, -1), APPROVALS, ...MENU.slice(-1)];
}

/** Ctrl and a number open a page. The first six are the menu, in its order. */
export const KEYS: Readonly<Record<string, Screen | undefined>> = {
  1: 'status',
  2: 'processes',
  3: 'history',
  4: 'folders',
  5: 'servers',
  6: 'settings',
  7: 'approvals',
  8: 'help',
  9: 'about',
};

export const SETTINGS_PLACES: readonly Row[] = [
  { id: 'general', label: tr('General'), detail: tr('Language, look, starting and closing'), glyph: 'home' },
  { id: 'pairing', label: tr('Browser'), detail: tr('The connected browser and the chat sites'), glyph: 'pair' },
  { id: 'privacy', label: tr('Permissions'), detail: tr('What the AI may do without asking, and on the web'), glyph: 'blocked' },
  { id: 'developers', label: tr('Advanced'), detail: tr('Limits, logs, notes, and other programs'), glyph: 'view-raw' },
  { id: 'help', label: tr('Help'), detail: tr('First steps, things to ask, and keys'), glyph: 'list' },
  { id: 'about', label: tr('About'), detail: tr('Version, updates and licences'), glyph: 'done' },
];

/** The place a page behind another belongs to. */
const BEHIND: Partial<Record<Screen, Screen>> = {
  schedules: 'processes',
  skills: 'servers',
  ...Object.fromEntries(SETTINGS_PLACES.map((p) => [p.id, 'settings'])),
};

export function placeOf(screen: Screen): Screen {
  return BEHIND[screen] ?? screen;
}

/** The name of a menu place. */
export function placeName(id: Screen): string {
  return MENU.find((p) => p.id === id)?.label ?? APPROVALS.label;
}
