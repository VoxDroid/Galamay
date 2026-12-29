// The language of the window: read before anything is drawn, told to the tray,
// the notifications and the browser's side panel, and changed by loading the
// window again, as its texts are put together when it starts.
import type { Backend } from './backend.ts';
import type { NativeWords } from './types.ts';
import { bestLanguage } from '../generated/i18n/languages.ts';
import { loadLanguage } from '../generated/i18n/load.ts';
import { tr, trn, type Catalog } from '../generated/i18n/tr.ts';

const FILES = import.meta.glob<Catalog>('../generated/i18n/locales/*.json', { import: 'default' });

/** The texts of one language, from the files the build holds. */
export async function readTexts(code: string, files: Partial<typeof FILES> = FILES): Promise<Catalog> {
  const file = files[`../generated/i18n/locales/${code}.json`];
  if (file === undefined) throw new Error(`no texts for ${code}`);
  return file();
}

/** Counts are written out up to 99; more are "99+". */
const COUNTED = 100;

/** What the tray and the notifications say, in the language set. */
export function nativeWords(): NativeWords {
  const each = (write: (n: number, vars: { n?: string }) => string): string[] =>
    Array.from({ length: COUNTED }, (_, i) => write(i + 1, i + 1 < COUNTED ? {} : { n: '99+' }));
  return {
    open: tr('Open Galamay'),
    quit: tr('Quit Galamay'),
    waiting: each((n, v) => trn(n, '{n} request waits for your answer.', '{n} requests wait for your answer.', v)),
    tip: each((n, v) => trn(n, 'Galamay: {n} request needs your answer', 'Galamay: {n} requests need your answer', v)),
    running: each((n, v) => trn(n, '{n} process running', '{n} processes running', v)),
    modes: {
      manual: tr('Approval mode: Manual'),
      accept_edits: tr('Approval mode: Accept edits'),
      auto: tr('Approval mode: Auto'),
      bypass: tr('Approval mode: Bypass'),
    },
    process: tr('There is news about a process the AI started. Open Galamay to see it.'),
    schedule: tr('There is news about a message Galamay sends by itself. Open Galamay to see it.'),
    stop_all: tr('Stop everything'),
    still_here: tr('Galamay is still running here. Quit it from this icon.'),
    working: tr('The AI is working'),
    finished: tr('The AI finished a task.'),
    stopped_early: tr('A task of the AI stopped early.'),
    paused: tr('A task of the AI is paused. Open Galamay to see why.'),
  };
}

/** Sets the language; returns the one chosen, null when the system's is followed. A window that cannot ask is in English. */
export async function startLanguage(backend: Pick<Backend, 'language' | 'useLanguage'>, system: readonly string[] = navigator.languages): Promise<string | null> {
  let chosen: string | null = 'en';
  try {
    chosen = await backend.language();
  } catch {
    // The window says what is wrong once it is drawn.
  }
  const now = await loadLanguage(chosen ?? bestLanguage(system) ?? 'en', readTexts);
  backend.useLanguage(now, now === 'en' ? null : nativeWords()).catch(() => undefined);
  return chosen;
}
