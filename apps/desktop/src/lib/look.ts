// How the window looks: the user's choices become attributes on the page's
// root, and design/tokens.css gives them their sizes, room and durations.
import { tr } from '../generated/i18n/tr.ts';
import type { Look } from './types.ts';

export const DEFAULT_LOOK: Look = { style: 'lively', text: 'medium', theme: 'system', spacing: 'roomy' };

interface Choice<T> {
  value: T;
  label: string;
  detail: string;
}

export const STYLES: Choice<Look['style']>[] = [
  { value: 'lively', label: tr('Lively'), detail: tr('The arm brings you questions and takes your answers away.') },
  { value: 'still', label: tr('Still'), detail: tr('The arm is drawn, and nothing moves.') },
  { value: 'simple', label: tr('Simple'), detail: tr('No arm and no movement. Just the words and the buttons.') },
];

export const TEXT_SIZES: Choice<Look['text']>[] = [
  { value: 'medium', label: tr('Medium'), detail: tr('The usual size.') },
  { value: 'large', label: tr('Large'), detail: tr('A little bigger everywhere.') },
  { value: 'larger', label: tr('Larger'), detail: tr('The biggest.') },
];

export const THEMES: Choice<Look['theme']>[] = [
  { value: 'system', label: tr('Same as your system'), detail: tr('Changes when your system does.') },
  { value: 'light', label: tr('Light'), detail: tr('Ink on paper.') },
  { value: 'dark', label: tr('Dark'), detail: tr('Paper on ink.') },
];

export const SPACINGS: Choice<Look['spacing']>[] = [
  { value: 'roomy', label: tr('Roomy'), detail: tr('More space between things.') },
  { value: 'compact', label: tr('Compact'), detail: tr('More fits in the window.') },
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
