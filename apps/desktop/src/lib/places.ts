// The pages behind Settings: everything that is set once or looked up now and then.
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
  { id: 'help', label: tr('How to use Galamay'), detail: tr('First steps, things to ask, and short answers'), glyph: 'list' },
  { id: 'look', label: tr('Look'), detail: tr('Language, movement, text size, colours and spacing'), glyph: 'read' },
  { id: 'pairing', label: tr('Pairing'), detail: tr('Connect the browser extension, or cut the link'), glyph: 'pair' },
  { id: 'sites', label: tr('Sites'), detail: tr('The chat sites Galamay works on'), glyph: 'chats' },
  { id: 'privacy', label: tr('Privacy and web'), detail: tr('Passwords and keys, access for new chats, notes, web tools'), glyph: 'blocked' },
  { id: 'commands', label: tr('Commands'), detail: tr('What may run, how long, and the logs'), glyph: 'settings' },
  { id: 'processes', label: tr('Processes'), detail: tr('What runs now, with its output'), glyph: 'running' },
  { id: 'schedules', label: tr('Scheduled messages'), detail: tr('Messages sent into a chat at a set time'), glyph: 'history' },
  { id: 'servers', label: tr('Tool servers'), detail: tr('More tools for the AI'), glyph: 'tools' },
  { id: 'skills', label: tr('Skills'), detail: tr('Skills, your prompts, roles and commands'), glyph: 'file' },
  { id: 'general', label: tr('Window and startup'), detail: tr('Closing, the tray, notifications, keyboard'), glyph: 'home' },
  { id: 'developers', label: tr('For developers'), detail: tr('Extra tools and the control server'), glyph: 'view-raw' },
  { id: 'about', label: tr('About'), detail: tr('Version, licences and the data folder'), glyph: 'done' },
];

/** Every page that belongs to Settings in the menu. */
export const IN_SETTINGS: ReadonlySet<Screen> = new Set<Screen>(['settings', ...SETTINGS_PLACES.map((p) => p.id)]);
