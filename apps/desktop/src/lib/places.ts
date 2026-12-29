// The rows of Settings: everything that is set once or looked up now and then.
import type { GlyphName } from '../generated/glyphs.ts';
import { tr } from '../generated/i18n/tr.ts';
import type { Screen } from './state.svelte.ts';

export interface Place {
  id: Screen;
  label: string;
  detail: string;
  glyph: GlyphName;
}

export const SETTINGS_PLACES: Place[] = [
  { id: 'general', label: tr('General'), detail: tr('Language, look, startup and closing'), glyph: 'read' },
  { id: 'pairing', label: tr('Browser'), detail: tr('The connection and the chat sites'), glyph: 'pair' },
  { id: 'privacy', label: tr('Permissions'), detail: tr('Approval mode, secrets, the web and command rules'), glyph: 'blocked' },
  { id: 'developers', label: tr('Advanced'), detail: tr('Logs, attachments, instruction files and other programs'), glyph: 'view-raw' },
  { id: 'help', label: tr('Help'), detail: tr('First steps, keys and short answers'), glyph: 'list' },
  { id: 'about', label: tr('About'), detail: tr('Version, updates and licence'), glyph: 'done' },
];

/** Every page that belongs to Settings in the menu. */
export const IN_SETTINGS: ReadonlySet<Screen> = new Set<Screen>(['settings', ...SETTINGS_PLACES.map((p) => p.id)]);
