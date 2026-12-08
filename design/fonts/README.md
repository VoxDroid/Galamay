# Bundled fonts

All three families are licensed under the SIL Open Font License, Version 1.1,
verified from the OFL.txt in each upstream repository (copied unmodified into
each family folder). None of the three OFL.txt files declares a Reserved Font
Name (the copyright line carries no "with Reserved Font Name" clause), so
bundling and renaming are not restricted by an RFN. The usual OFL conditions
still apply: keep the copyright notice and licence text with the fonts, do not
sell the fonts on their own, and a modified version may not use the original
name if one is reserved (none is).

Files are the upstream-built variable WOFF2 files, copied byte for byte and
renamed only to drop the brackets from the file names. They were not converted
or subset. Each file has an upright and an italic variant.

Note: the default instance recorded in each variable font is not Regular
(Fraunces defaults to wght 900 and WONK 1, Atkinson Hyperlegible Mono to
wght 200). Always set `font-weight` and `font-variation-settings` explicitly
in the @font-face and in use.

## Fraunces

- Source: https://github.com/undercasetype/Fraunces (Undercase Type)
- Commit: 7ccdec31c6028118dce3e47fe864e3744460371d (default branch head when fetched, 2026-12-08); font version 1.003
- Licence: SIL OFL 1.1, copyright 2018 The Fraunces Project Authors
- Axes: opsz 9-144, SOFT 0-100, wght 100-900, WONK 0-1

| File | Upstream path | SHA-256 |
| --- | --- | --- |
| fraunces/Fraunces-VF.woff2 (upright) | fonts/webfonts/variable/Fraunces[SOFT,WONK,opsz,wght].woff2 | e6638ea113d0027354a08f957a4068975c8066395a0d0f7bb7861f6409621be3 |
| fraunces/Fraunces-Italic-VF.woff2 (italic) | fonts/webfonts/variable/Fraunces-Italic[SOFT,WONK,opsz,wght].woff2 | a61bef9d19ae97bbb5c5f3613873ecfd4258ada3f10ed7e20ca3115534695cf2 |
| fraunces/OFL.txt | OFL.txt | bdf4c22802eaf804f998195871c6b8938aac2ac14b2d78a8bd66a6f1eced833b |

## Atkinson Hyperlegible Next

- Source: https://github.com/googlefonts/atkinson-hyperlegible-next (Braille Institute, via Google Fonts)
- Commit: 7925f50f649b3813257faf2f4c0b381011f434f1 (default branch head when fetched, 2026-12-08); font version 2.001
- Licence: SIL OFL 1.1, copyright 2020-2024 The Atkinson Hyperlegible Next Project Authors
- Axes: wght 200-800

| File | Upstream path | SHA-256 |
| --- | --- | --- |
| atkinson-hyperlegible-next/AtkinsonHyperlegibleNext-VF.woff2 (upright) | fonts/webfonts/AtkinsonHyperlegibleNext[wght].woff2 | abde1ad5cf78b9ac575ef90d991f2e9101eb0b3b6668bde9a00e2e1e27d99afd |
| atkinson-hyperlegible-next/AtkinsonHyperlegibleNext-Italic-VF.woff2 (italic) | fonts/webfonts/AtkinsonHyperlegibleNext-Italic[wght].woff2 | 34491c5a87f711d314637962f69267d28c7df3ed498082c990cdfbbc02ebf3f2 |
| atkinson-hyperlegible-next/OFL.txt | OFL.txt | aca6a428580965d2297d1b718042dd427c2a9443ece3b0d02d758e161e0c4030 |

## Atkinson Hyperlegible Mono

- Source: https://github.com/googlefonts/atkinson-hyperlegible-next-mono (Braille Institute, via Google Fonts)
- Commit: 154d50362016cc3e873eb21d242cd0772384c8f9 (default branch head when fetched, 2026-12-08); font version 2.001
- Licence: SIL OFL 1.1, copyright 2020-2024 The Atkinson Hyperlegible Mono Project Authors
- Axes: wght 200-800

| File | Upstream path | SHA-256 |
| --- | --- | --- |
| atkinson-hyperlegible-mono/AtkinsonHyperlegibleMono-VF.woff2 (upright) | fonts/webfonts/AtkinsonHyperlegibleMono[wght].woff2 | 4cf41c5cacdb2e98311929f3a482e95b2299ca34e6f389e8968a9075e355d58a |
| atkinson-hyperlegible-mono/AtkinsonHyperlegibleMono-Italic-VF.woff2 (italic) | fonts/webfonts/AtkinsonHyperlegibleMono-Italic[wght].woff2 | 6cc3d58e20a4126f837f96ad2ff750628cae6112b8b915794b5c82712b3c1550 |
| atkinson-hyperlegible-mono/OFL.txt | OFL.txt | 1ebb31cf7393164f20d10c1d48406cddb5314feff8465531cf1e4ba37e9dd740 |
