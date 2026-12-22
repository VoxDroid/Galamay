/** The languages Galamay speaks. `name` is the language's own name for itself. */
export interface Language {
  code: string;
  name: string;
  english: string;
}

export const LANGUAGES = [
  { code: 'en', name: 'English', english: 'English' },
  { code: 'de', name: 'Deutsch', english: 'German' },
  { code: 'es', name: 'Español', english: 'Spanish' },
  { code: 'fil', name: 'Filipino', english: 'Filipino' },
  { code: 'fr', name: 'Français', english: 'French' },
  { code: 'id', name: 'Bahasa Indonesia', english: 'Indonesian' },
  { code: 'it', name: 'Italiano', english: 'Italian' },
  { code: 'pl', name: 'Polski', english: 'Polish' },
  { code: 'pt-BR', name: 'Português (Brasil)', english: 'Portuguese (Brazil)' },
  { code: 'tr', name: 'Türkçe', english: 'Turkish' },
  { code: 'vi', name: 'Tiếng Việt', english: 'Vietnamese' },
  { code: 'ru', name: 'Русский', english: 'Russian' },
  { code: 'ja', name: '日本語', english: 'Japanese' },
  { code: 'ko', name: '한국어', english: 'Korean' },
  { code: 'zh-CN', name: '简体中文', english: 'Chinese (Simplified)' },
] as const satisfies readonly Language[];

export type LanguageCode = (typeof LANGUAGES)[number]['code'];

export function isLanguage(code: string): code is LanguageCode {
  return LANGUAGES.some((l) => l.code === code);
}

/** The first of the wanted languages that Galamay speaks, or null. Traditional Chinese is not taken for Simplified. */
export function bestLanguage(wanted: readonly string[]): LanguageCode | null {
  for (const tag of wanted) {
    if (/^zh\b/i.test(tag)) {
      if (!/hant|-tw|-hk|-mo/i.test(tag)) return 'zh-CN';
      continue;
    }
    if (/^(fil|tl)\b/i.test(tag)) return 'fil';
    if (/^pt\b/i.test(tag)) return 'pt-BR';
    const base = tag.toLowerCase().split('-')[0] ?? '';
    const found = LANGUAGES.find((l) => l.code === base);
    if (found) return found.code;
  }
  return null;
}
