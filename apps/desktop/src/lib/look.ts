// How the window looks: the user's choices become attributes on the page's
// root, and design/tokens.css gives them their sizes, room and durations.
import type { Look } from './types.ts';

export const DEFAULT_LOOK: Look = { style: 'lively', text: 'medium', theme: 'system', spacing: 'roomy' };

interface Choice<T> {
  value: T;
  label: string;
  detail: string;
}

export const STYLES: Choice<Look['style']>[] = [
  { value: 'lively', label: 'Lively', detail: 'The arm brings you questions and takes your answers away.' },
  { value: 'still', label: 'Still', detail: 'The arm is drawn, and nothing moves.' },
  { value: 'simple', label: 'Simple', detail: 'No arm and no movement. Just the words and the buttons.' },
];

export const TEXT_SIZES: Choice<Look['text']>[] = [
  { value: 'medium', label: 'Medium', detail: 'The usual size.' },
  { value: 'large', label: 'Large', detail: 'A little bigger everywhere.' },
  { value: 'larger', label: 'Larger', detail: 'The biggest.' },
];

export const THEMES: Choice<Look['theme']>[] = [
  { value: 'system', label: 'Same as your system', detail: 'Changes when your system does.' },
  { value: 'light', label: 'Light', detail: 'Ink on paper.' },
  { value: 'dark', label: 'Dark', detail: 'Paper on ink.' },
];

export const SPACINGS: Choice<Look['spacing']>[] = [
  { value: 'roomy', label: 'Roomy', detail: 'More space between things.' },
  { value: 'compact', label: 'Compact', detail: 'More fits in the window.' },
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
