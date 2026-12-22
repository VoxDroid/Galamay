// The pages behind Settings: everything that is set once or looked up now and then.
import type { GlyphName } from '../generated/glyphs.ts';
import type { Screen } from './state.svelte.ts';

export interface Place {
  id: Screen;
  label: string;
  detail: string;
  glyph: GlyphName;
}

export const SETTINGS_PLACES: Place[] = [
  { id: 'help', label: 'How to use Galamay', detail: 'First steps, things to ask, and short answers', glyph: 'read' },
  { id: 'look', label: 'Look', detail: 'Movement, text size, colours and spacing', glyph: 'read' },
  { id: 'pairing', label: 'Pairing', detail: 'Connect the browser extension, or cut the link', glyph: 'pair' },
  { id: 'sites', label: 'Sites', detail: 'The chat sites Galamay works on', glyph: 'chats' },
  { id: 'privacy', label: 'Privacy and web', detail: 'Passwords and keys, access for new chats, notes, web tools', glyph: 'blocked' },
  { id: 'commands', label: 'Commands', detail: 'What may run, how long, and the logs', glyph: 'settings' },
  { id: 'processes', label: 'Processes', detail: 'What runs now, with its output', glyph: 'running' },
  { id: 'schedules', label: 'Scheduled messages', detail: 'Messages sent into a chat at a set time', glyph: 'chats' },
  { id: 'servers', label: 'Tool servers', detail: 'More tools for the AI', glyph: 'tools' },
  { id: 'skills', label: 'Skills', detail: 'Skills, your prompts, roles and commands', glyph: 'file' },
  { id: 'general', label: 'Window and startup', detail: 'Closing, the tray, notifications, keyboard', glyph: 'home' },
  { id: 'developers', label: 'For developers', detail: 'Extra tools and the control server', glyph: 'list' },
  { id: 'about', label: 'About', detail: 'Version, licences and the data folder', glyph: 'done' },
];

/** Every page that belongs to Settings in the menu. */
export const IN_SETTINGS: ReadonlySet<Screen> = new Set<Screen>(['settings', ...SETTINGS_PLACES.map((p) => p.id)]);
