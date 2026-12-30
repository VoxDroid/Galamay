// How the window looks: the user's choices become attributes on the page's
// root, and design/tokens.css gives them their sizes, room and durations.
import { tr } from '../generated/i18n/tr.ts';
import type { Look } from './types.ts';

export const DEFAULT_LOOK: Look = { style: 'lively', text: 'medium', theme: 'system', spacing: 'roomy' };

interface Choice<T> {
  value: T;
  label: string;
}

export const STYLES: (Choice<Look['style']> & { detail: string })[] = [
  { value: 'lively', label: tr('Lively'), detail: tr('The arm brings you questions and takes your answers away.') },
  { value: 'still', label: tr('Still'), detail: tr('The arm is drawn, and nothing moves.') },
  { value: 'simple', label: tr('Simple'), detail: tr('No arm and no movement. Just the words and the buttons.') },
];

export const TEXT_SIZES: Choice<Look['text']>[] = [
  { value: 'medium', label: tr('Medium') },
  { value: 'large', label: tr('Large') },
  { value: 'larger', label: tr('Larger') },
];

export const THEMES: Choice<Look['theme']>[] = [
  { value: 'system', label: tr('Same as your system') },
  { value: 'light', label: tr('Light') },
  { value: 'dark', label: tr('Dark') },
];

export const SPACINGS: Choice<Look['spacing']>[] = [
  { value: 'roomy', label: tr('Roomy') },
  { value: 'compact', label: tr('Compact') },
];

/** Puts the look on the page. The theme attribute is left off while the colours follow Windows. */
export function applyLook(look: Look, root: HTMLElement = document.documentElement): void {
  root.dataset['motion'] = look.style;
  root.dataset['text'] = look.text;
  root.dataset['spacing'] = look.spacing;
  if (look.theme === 'system') delete root.dataset['theme'];
  else root.dataset['theme'] = look.theme;
}

/** Whether the arm is drawn at all. */
export const hasArm = (look: Look): boolean => look.style !== 'simple';
