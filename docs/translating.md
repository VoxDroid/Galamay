# Languages

Galamay's window, its tray entry and notifications, the browser side panel and
the chip on chat pages can be shown in the languages listed in
`i18n/src/languages.ts`. The setting is in the app under Settings, General; the
extension follows the app.

The translations are made by a computer and checked by scripts and a second
reading, not by native speakers. Corrections are welcome: change the line in
`i18n/locales/<language>.json` and open a pull request.

## What stays English

- Everything the AI reads: the instructions, the results, the tools. The way
  Galamay works is therefore the same in every language.
- Paths, commands, file names, titles and whatever a file, a site, a tool
  server or the AI wrote.
- The logs, and a sentence of the engine for which it is not certain which of
  its words are a value (a file may be called anything).

## How it works

- The English text stands in the code and is the key: `tr('Open the folder')`.
  A text without a translation is shown in English, so nothing is ever empty.
- `trn` is for texts that depend on a number, `<Tr>` for sentences with
  something drawn in them, `trMark` for texts written before the language is
  known, and `say` for sentences the engine wrote: it knows them again by
  their fixed words, from `i18n/engine.json`.
- The language is set before the rest of a page loads, so changing it loads
  the page again.

## Changing texts and adding a language

- `pnpm -C i18n check` lists what is wrong, unused, or shown without a
  translation call; with `--complete` a missing text fails too. Every
  translation must keep the places (`{path}`), the marks (`<b>`), the plural
  forms and the paragraphs of the English.
- When an English text changes, its translations no longer match and are
  dropped with `node i18n/scripts/batch.ts prune <language>`; the text is
  English until it is translated again.
- `node i18n/scripts/batch.ts out <language> <folder>` writes what is missing
  as numbered files, `in` takes the answers and refuses those that break a
  rule.
- A new language needs a line in `i18n/src/languages.ts`, a file in
  `i18n/locales`, and, when the bundled faces cannot write it, fonts at the
  end of `design/tokens.css`. Languages written from right to left need work
  on the layout first.
