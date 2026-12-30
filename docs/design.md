# Galamay design guidelines

For the engineers building the desktop app and the extension side panel (Svelte 5). Every token named here is defined, with the same value, in `design/tokens.css`. If the two disagree, this file wins and the CSS is the bug.

## The idea

An octopus keeps most of its neurons in its arms. Each arm feels, grips and lets go on its own while one mind decides. Galamay is that arm for a chat: it does the handling and the chat does the thinking. The icon is one arm, hand-modelled in Blender and drawn like a block print. It loops a full turn and curls its tip back in: the undo gesture, and a loop you can always come back round. Its root swells in from a hairline point, like the first touch of a brush, so the arm has no cut end.

Four rules come out of that picture, and everything below follows from them:

1. **Print, not glass.** Flat inks, a keyline, hard edges. No gradients, blur or glow. A print looks made by a hand and holds up at small sizes.
2. **The taper means "acting".** Anything that acts on your computer (a tool card) carries a spine that tapers like an arm, from its root to its tip.
3. **The sucker means "state".** Circles are reserved for suckers: status glyphs, the sucker dots of the icon set, and a radio, the one choice of a group that is held. A sucker either grips or it doesn't, so state is shown as a ring that fills, opens or closes.
4. **Every motion can run backwards.** Undo is to play the original animation in reverse (not built yet; see Motion). Nothing moves in a way that can't be taken back.

## App icon

- Source: `design/icon/galamay-icon.blend`. The geometry is rebuilt by the text blocks `gm_arm_lib` (arm, suckers, taper) and `gm_build_icon` (the parameters of both variants) inside the file.
- Re-render: `blender -b design/icon/galamay-icon.blend --python design/icon/render_icon.py`. It writes `design/icon/out/galamay-{1024,512,256,128,64,48,32,16}.png` and `galamay.ico`.
- Two variants. **Main** (two rows of suckers, brush-point root) is used at 64 px and up. **Small** is used at 48, 32 and 16 px: a heavier arm, one sparse row of suckers and a thicker keyline. It is drawn separately, not scaled down, because the main mark turns into a pale ring below 48 px.
- Both have a transparent background and are checked on cream, white, grey, near-black and black (`design/icon/preview-grounds.png`). On dark grounds the ink keyline drops out and the madder arm carries the silhouette.
- Don't put the mark on a plate or tile, recolour it, add a gradient or shadow, or set it next to the word "AI". To show it on madder, use the cream suckers only.

## Colour

### Pigments

The five inks of the icon. They belong to the mark and to illustrations. Don't use them for UI text; use the roles below, which are tuned for contrast.

| Token | Value | From the mark |
| --- | --- | --- |
| `--gm-pigment-ink` | `#1C1214` | keyline ink of the mark |
| `--gm-pigment-madder` | `#B4452B` | the arm |
| `--gm-pigment-madder-deep` | `#7E2A1B` | the arm's shadow |
| `--gm-pigment-blush` | `#E3A48A` | the sucker side of the arm |
| `--gm-pigment-sucker` | `#F3E7D3` | the suckers |

### Roles

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `--gm-bg` | `#F4EDE2` | `#16100E` | window and panel background |
| `--gm-surface` | `#FBF8F2` | `#211816` | cards, sheets, menus |
| `--gm-sunk` | `#ECE3D5` | `#100B0A` | wells: inputs, diffs, terminal output |
| `--gm-line` | `#D8CAB6` | `#3A2B27` | hairline dividers (decorative only) |
| `--gm-line-strong` | `#8A7666` | `#7A675C` | borders that identify a control (inputs, outline buttons) |
| `--gm-keyline` | `#1C1214` | `#F3E7D3` | the ink keyline: focus ring, approval prompt edge |
| `--gm-text` | `#1C1214` | `#F3E7D3` | body text |
| `--gm-text-muted` | `#5C4B43` | `#BFAE9F` | secondary text, node names, line numbers |
| `--gm-text-faint` | `#6E5C52` | `#9A887B` | placeholders, timestamps |
| `--gm-accent` | `#A63E25` | `#E5805F` | madder: buttons that change files, the running arm |
| `--gm-accent-strong` | `#8E3220` | `#F0A084` | accent hover and pressed |
| `--gm-accent-held` | `#4A1A0F` | `#FFE4D6` | how far a press-and-hold has got, on an accent button |
| `--gm-on-accent` | `#FFF8EE` | `#1C1214` | text on an accent fill |
| `--gm-accent-tint` | `#F5DDD3` | `#3A1D15` | accent wash behind escapes and selected text |

- `--gm-accent` (madder) means **"this changes your files"**. It is used for the approve button of a write, move, rename or delete, for the running state and for the brand. There are two named exceptions, both in both apps: the escapes of hidden characters (see "Hidden and look-alike characters" below) are madder on `--gm-accent-tint`, because an escape is a warning that a name is not what it looks like; and selected text is highlighted in `--gm-accent-tint` behind `--gm-text`. It is not used for links (those use `--gm-text` with an underline), for decoration or for read-only actions. In the light theme it is darker than the pigment so that it passes 4.5:1 as text.
- The backgrounds are warm paper and warm ink, never neutral grey. The page is the paper the print sits on.

### Status

Each status has `-fg` (chip text and glyph), `-bg` (chip fill) and `-mark` (the card spine and a glyph on its own). Status is never shown by colour alone: a chip always has its glyph and its word.

The risk class of a command reuses three of these palettes, with no colour of its own: `safe` has the look of `done`, `caution` the look of `needs approval`, and `dangerous` the look of `failed`, the one chip that inverts. The chip shows the word (`safe`, `caution`, `dangerous`) beside the glyph, in the approval and in History.

| Status | Meaning | Light fg / bg / mark | Dark fg / bg / mark |
| --- | --- | --- | --- |
| `waiting` | queued, not started | `#5E5049` / `#E9E0D4` / `#5E5049` | `#BFAE9F` / `#2C221F` / `#BFAE9F` |
| `approval` | needs your approval | `#7A5200` / `#F5E2B3` / `#7A5200` | `#F2C35C` / `#3A2A0C` / `#F2C35C` |
| `running` | the arm is working | `#953820` / `#F6DBCF` / `#953820` | `#F2906F` / `#3E1E16` / `#F2906F` |
| `done` | finished, undo available | `#2D6638` / `#D9EAD6` / `#2D6638` | `#8ECB95` / `#173020` / `#8ECB95` |
| `failed` | the tool failed (ink: the only chip that inverts) | `#FBF3E8` / `#1C1214` / `#1C1214` | `#1C1214` / `#F3E7D3` / `#F3E7D3` |
| `blocked` | stopped by a permission rule (blue ring) | `#1946A0` / `#DCE5F8` / `#1946A0` | `#94B4FF` / `#15244A` / `#94B4FF` |
| `paused` | paused by you or by a message cap | `#44535C` / `#DFE4E6` / `#44535C` | `#AEBCC4` / `#232B30` / `#AEBCC4` |

- **Blocked** uses the blue of the blue-ringed octopus, whose rings flash as a warning. It is the only blue in the system, so it can't be confused with anything else.
- **Failed** is ink: the chip inverts the page, like an octopus inking when something goes wrong. It is the only inverted chip.
- **Running** is madder, the colour of the arm itself.

### Diffs

| Token | Light | Dark |
| --- | --- | --- |
| `--gm-diff-add-bg` | `#DDEDD9` | `#15291A` |
| `--gm-diff-add-fg` | `#24552F` | `#9AD3A1` |
| `--gm-diff-add-word` | `#BCDDB5` | `#22492C` |
| `--gm-diff-del-bg` | `#F6DCD3` | `#34160F` |
| `--gm-diff-del-fg` | `#7E2A1B` | `#F4A68C` |
| `--gm-diff-del-word` | `#EDBBA9` | `#5A2417` |

### Contrast (WCAG 2.1, checked)

Text pairs need 4.5:1. Control borders, glyphs and spines need 3:1. Decorative hairlines (`--gm-line`) are exempt and must never be the only thing that marks a control.

| Foreground | Background | Light | Dark | Needs |
| --- | --- | --- | --- | --- |
| `--gm-text` | `--gm-bg` | 15.8 | 15.4 | 4.5 |
| `--gm-text` | `--gm-surface` | 17.3 | 14.2 | 4.5 |
| `--gm-text` | `--gm-sunk` | 14.4 | 16.0 | 4.5 |
| `--gm-text-muted` | `--gm-bg` | 7.1 | 8.8 | 4.5 |
| `--gm-text-muted` | `--gm-surface` | 7.8 | 8.1 | 4.5 |
| `--gm-text-muted` | `--gm-sunk` | 6.5 | 9.1 | 4.5 |
| `--gm-text-faint` | `--gm-bg` | 5.4 | 5.5 | 4.5 |
| `--gm-text-faint` | `--gm-surface` | 6.0 | 5.1 | 4.5 |
| `--gm-text-faint` | `--gm-sunk` | 5.0 | 5.8 | 4.5 |
| `--gm-accent` | `--gm-bg` | 5.4 | 6.8 | 4.5 |
| `--gm-accent` | `--gm-surface` | 5.9 | 6.3 | 4.5 |
| `--gm-accent-strong` | `--gm-surface` | 7.5 | 8.3 | 4.5 |
| `--gm-on-accent` | `--gm-accent` | 6.0 | 6.6 | 4.5 |
| `--gm-on-accent` | `--gm-accent-strong` | 7.6 | 8.8 | 4.5 |
| `--gm-on-accent` | `--gm-accent-held` | 13.8 | 15.1 | 4.5 |
| `--gm-accent-held` | `--gm-accent` | 2.3 | 2.3 | not text: the edge of the fill also has a keyline |
| `--gm-text` | `--gm-accent-tint` | 14.1 | 12.6 | 4.5 |
| `--gm-accent` | `--gm-accent-tint` | 4.8 | 5.6 | 4.5 |
| `--gm-line-strong` | `--gm-surface` | 4.1 | 3.2 | 3 |
| `--gm-line-strong` | `--gm-bg` | 3.7 | 3.5 | 3 |
| `--gm-keyline` | `--gm-surface` | 17.3 | 14.2 | 3 |
| `--gm-diff-add-fg` | `--gm-diff-add-bg` | 7.1 | 8.9 | 4.5 |
| `--gm-diff-add-fg` | `--gm-diff-add-word` | 5.9 | 5.9 | 4.5 |
| `--gm-diff-del-fg` | `--gm-diff-del-bg` | 7.2 | 8.4 | 4.5 |
| `--gm-diff-del-fg` | `--gm-diff-del-word` | 5.5 | 6.3 | 4.5 |
| `--gm-text` | `--gm-diff-add-bg` | 15.0 | 12.6 | 4.5 |
| `--gm-text` | `--gm-diff-del-bg` | 14.0 | 13.6 | 4.5 |
| `--gm-status-waiting-fg` | `--gm-status-waiting-bg` | 5.9 | 7.2 | 4.5 |
| `--gm-status-waiting-mark` | `--gm-surface` | 7.3 | 8.1 | 3 |
| `--gm-status-approval-fg` | `--gm-status-approval-bg` | 5.4 | 8.4 | 4.5 |
| `--gm-status-approval-mark` | `--gm-surface` | 6.5 | 10.6 | 3 |
| `--gm-status-running-fg` | `--gm-status-running-bg` | 5.6 | 6.4 | 4.5 |
| `--gm-status-running-mark` | `--gm-surface` | 6.9 | 7.5 | 3 |
| `--gm-status-done-fg` | `--gm-status-done-bg` | 5.4 | 7.5 | 4.5 |
| `--gm-status-done-mark` | `--gm-surface` | 6.5 | 9.2 | 3 |
| `--gm-status-failed-fg` | `--gm-status-failed-bg` | 16.7 | 15.0 | 4.5 |
| `--gm-status-failed-mark` | `--gm-surface` | 17.3 | 14.2 | 3 |
| `--gm-status-blocked-fg` | `--gm-status-blocked-bg` | 6.8 | 7.4 | 4.5 |
| `--gm-status-blocked-mark` | `--gm-surface` | 8.2 | 8.5 | 3 |
| `--gm-status-paused-fg` | `--gm-status-paused-bg` | 6.2 | 7.4 | 4.5 |
| `--gm-status-paused-mark` | `--gm-surface` | 7.5 | 8.9 | 3 |

## Typography

| Role | Typeface | Licence | Why |
| --- | --- | --- | --- |
| Display | **Fraunces** (Undercase Type), variable, axes `opsz`, `wght`, `SOFT`, `WONK` | SIL Open Font License 1.1 | Set with `SOFT` 100 and `WONK` 1, its terminals go round and fleshy and a few letters lean on their own. That is the arm's soft, slightly wilful hand. |
| Text | **Atkinson Hyperlegible Next** (Braille Institute), variable weight | SIL Open Font License 1.1 | Built to keep look-alike characters apart (I l 1, O 0, rn m). The UI asks people to approve file names, paths and counts, so telling `l0g` from `log` is a safety feature. |
| Mono | **Atkinson Hyperlegible Mono** (Braille Institute) | SIL Open Font License 1.1 | Same skeleton as the text face, for paths, diffs, terminal output and "View raw". |

- Bundle each family's upright variable `.woff2` and its `OFL.txt` with the app (the italic files are in `design/fonts` but are not shipped) and load them with `@font-face` from local files. Never fetch fonts from a CDN: Galamay is local-first and must render offline. Confirm the licence file in each download before shipping.
| Token | Value |
| --- | --- |
| `--gm-font-display` | `"Fraunces", "Iowan Old Style", Georgia, serif` |
| `--gm-font-text` | `"Atkinson Hyperlegible Next", "Segoe UI", system-ui, sans-serif` |
| `--gm-font-mono` | `"Atkinson Hyperlegible Mono", "Cascadia Mono", Consolas, monospace` |
| `--gm-display-axes` | `"SOFT" 100, "WONK" 1` (apply with `font-variation-settings`) |

The fallbacks are only there for a broken install. The bundled faces are the design.

They cannot write every language: Russian, Vietnamese, Chinese, Japanese and Korean use faces of the system, set by the page's `lang` at the end of `design/tokens.css`. A text is never put together letter by letter from two faces of the same script.

| Token (size / leading) | Value | Face, weight | Use |
| --- | --- | --- | --- |
| `--gm-size-xs` / `--gm-leading-xs` | 14px / 18px | Text 600 | chips, counts, timestamps |
| `--gm-size-sm` / `--gm-leading-sm` | 15px / 21px | Text 400 and 600 | card summaries, secondary rows |
| `--gm-size-md` / `--gm-leading-md` | 16px / 23px | Text 400 | default UI text, buttons (600) |
| `--gm-size-lg` / `--gm-leading-lg` | 18px / 26px | Text 400 | the one-sentence approval question, notice headlines |
| `--gm-size-mono` / `--gm-leading-mono` | 15px / 22px | Mono 400 | paths, diffs, terminal, raw view |
| `--gm-size-d1` / `--gm-leading-d1` | 22px / 28px | Display 620 | section titles in the app window, the Galamay wordmark |
| `--gm-size-d2` / `--gm-leading-d2` | 34px / 40px | Display 620 | page titles (Approvals, Folders, History, Pairing; the extension's pairing page) |
| `--gm-size-d3` / `--gm-leading-d3` | 38px / 44px | Display 620 | the status headline, empty states, start-failure titles |
| `--gm-size-d4` / `--gm-leading-d4` | 48px / 52px | Mono 600 | the pairing code (the only use; set in Mono, not Display) |

These are the Medium sizes. In the desktop app the user can choose Large or Larger (Look, below), which raise every size by about 2 px and 4 px, and the hit target and the chips with them.

Weights: `--gm-weight-regular` 400, `--gm-weight-strong` 600, `--gm-weight-display` 620.

- Fraunces is only for 20 px and up, and never inside cards, chips, buttons, menus or the side panel's card list. Dense UI is Atkinson.
- Sentence case everywhere. No all-caps labels and no letter-spaced eyebrows.
- Paths are mono. In both apps a path of up to 160 characters is shown whole and wraps (`PATH_SHOWN_WHOLE`); only a longer one is cut in the middle to 160 (`~/Downloads/.../final_v3 (2).png`), so the file name stays visible, with "Show all N characters" beside it. Counts in approvals are exact ("214 files"), never "200+".

## Shape, space, borders, elevation

**Space** is a 4 px grid with one half step: `--gm-space-1` 2px, `--gm-space-2` 4px, `--gm-space-3` 8px, `--gm-space-4` 12px, `--gm-space-5` 16px, `--gm-space-6` 24px, `--gm-space-7` 32px, `--gm-space-8` 48px. Card padding is `--gm-space-4`, the gap between cards is `--gm-space-3`, and section gaps are `--gm-space-5`. Minimum hit target is `--gm-hit-min` (36px). Glyphs come in `--gm-icon-sm` 16px, `--gm-icon-md` 20px and `--gm-icon-lg` 24px.

**Radius.** `--gm-radius-sm` 4px for chips, inputs and buttons. `--gm-radius-md` 10px for cards. `--gm-radius-lg` 16px for sheets (none is built yet); dialogs use `--gm-radius-md`. A card's top-left corner is `--gm-radius-root` 2px, because that is where the arm's spine is rooted, so cards are `border-radius: var(--gm-radius-root) var(--gm-radius-md) var(--gm-radius-md) var(--gm-radius-md)`. No pill shapes: circles are kept for status glyphs and for a radio, the choice of one ("Check boxes and choices").

**Borders.** `--gm-border-hair` (1px) in `--gm-line` divides rows. Controls are outlined in `--gm-line-strong`. The ink keyline, `--gm-border-key` (1.5px) in `--gm-keyline`, is used only for keyboard focus (offset by `--gm-focus-offset`) and for the edge of raised panels (see Elevation). It is the same keyline that outlines the icon.

**The spine.** Every tool card has a spine on its left edge in its status `-mark` colour, tapering from `--gm-spine-width` (4px) at the top to `--gm-spine-tip` (1px) at the bottom:

```css
.card { position: relative; border-radius: var(--gm-radius-root) var(--gm-radius-md) var(--gm-radius-md) var(--gm-radius-md); }
.card::before {
  content: ""; position: absolute; inset: 0 auto 0 0; width: var(--gm-spine-width);
  background: var(--gm-spine-color);
  clip-path: polygon(0 0, 100% 0, var(--gm-spine-tip) 100%, 0 100%);
}
.card[data-status="running"] { --gm-spine-color: var(--gm-status-running-mark); }
```

`--gm-spine-color` defaults to `var(--gm-status-waiting-mark)` in `tokens.css`. A card sets it to the `-mark` token of its current status, as in the last line.

**Elevation.** Prints don't float, so nothing has a blurred shadow. There are two levels. **Flat** (the default): separate things by surface tone (`--gm-bg`, `--gm-surface`, `--gm-sunk`) and hairlines. **Raised** is only for the approval prompt, the desktop app's approval band, confirmations, notices and the line that asks about a dropped folder: `box-shadow: var(--gm-elev-raised)`, a hard plate offset 3 px down, like a second print pass. Its value is `0 3px 0 0 rgba(28, 18, 20, 0.18)` in light and `0 3px 0 0 rgba(0, 0, 0, 0.55)` in dark.

## Motion

| Token | Value | Use |
| --- | --- | --- |
| `--gm-dur-tap` | 120ms | hover, press, chip colour change |
| `--gm-dur-reach` | 200ms | a card arriving, a row expanding |
| `--gm-dur-undo` | 240ms | an undo playing the original motion backwards (reserved; not used yet) |
| `--gm-dur-sheet` | 320ms | a page of the desktop app coming in |
| `--gm-dur-hold` | 600ms | press-and-hold to approve a delete |
| `--gm-dur-wave` | 1600ms | one pass of the running wave down a spine |
| `--gm-ease-reach` | `cubic-bezier(0.2, 0, 0, 1)` | anything entering: quick start, long settle |
| `--gm-ease-return` | `cubic-bezier(0.4, 0, 1, 1)` | anything leaving or drawing back |

- **Reach and settle.** Things enter with a short fade and a 4 px drop into place (the `gm-reach` animation, `--gm-dur-reach`, `--gm-ease-reach`). There is no bounce or overshoot: careful hands don't wobble. (A tag hanging from the arm does swing, because it hangs; see The arm.)
- **Running** is a wave, not a spinner: a band of `--gm-status-running-bg` travels down the spine from root to tip every `--gm-dur-wave`, like a contraction moving along an arm. It is the only looping animation in the product. At rest nothing moves and nothing is drawn.
- **Undo** (not built yet: undo has no motion of its own so far) is to reverse whatever happened. A moved row slides back to where it came from, a deleted row reappears from where it left, and the card's spine retracts and re-extends in the `done` colour.
- **Hold to approve deletes.** For deletes and overwrites the approve button fills from left to right in `--gm-accent-held`, with a keyline at the front of the fill, over `--gm-dur-hold` while it is held (the button keeps its colour under the pointer, or the fill could not be seen), and releasing early cancels. Keyboard: hold Enter or Space for the same time. It stands for the grip of the suckers: a delete needs a deliberate hold, not a twitch.
- **The menu and the pages** (desktop). The marker beside the menu stretches towards the new place and draws in behind it; the page's parts come in one after another from the side of the menu they were chosen from, and from the other side on the way back.
- **Ink** (desktop). Changing between light and dark spreads the new colours from the button as a blot with an uneven edge (`apps/desktop/src/lib/ink.ts`).
- **Reduced motion.** `tokens.css` sets every animation duration to 0. `--gm-dur-hold` stays, because it is a safety delay, not an animation. The running wave becomes a static spine in `--gm-status-running-mark`, and the word "running" stays.

## The arm

In the desktop window Galamay is a living arm: the icon's arm, drawn again for every frame. The geometry is `design/arm/arm.js`; when it moves is `apps/desktop/src/lib/stage.ts`.

- **What it does.** On Home it rests as a loose coil when nothing waits. When a question comes it brings a tag with the question's words and holds it up. Opening the question opens the tag into the card and the arm leaves. After the last answer it takes the card, as a tag that says what was answered ("Allowed: ..."), into History; a denied one it takes away. On the other pages a waiting tag leans under the menu.
- **The tag** is a paper label with a raised tab and an eyelet: one outline (`tagTop`), never two shapes laid over each other, with a 2 px keyline and the hard plate under it.
- **The grip.** The arm comes from behind the tag, turns over its tab and lays its tip on the front. The grip has one fixed curve whatever the pose, so every turn is the same; the tip opens before it lets go and closes once it stands over the tab. Suckers are always on the inside of the curl.
- **It hangs.** The tag is a pendulum driven by how the grip moves, at most 14 degrees either way.
- **It is a picture, not a control that answers.** It lets every click through except on the tag, which opens Approvals. The tag shows the engine's own sentence, hidden characters escaped, and says "Allowed", never "Moved", because the work has only begun. Nothing may lie over an open question once it can be answered: the opening tag is gone well before the buttons unlock, and a question that comes while the arm carries an answer clears the arm away at once.
- **It keeps clear.** It rests only where no text is under it, and stays out of the window where there is no room beside the words. While it moves it may pass over them.
- **It sleeps.** One clock runs while something moves and stops when nothing does.

The README wears the same arm. `node design/readme/render.mjs` draws its banner, dividers, diagram and footer from `arm.js`, the fonts, the glyphs and `tokens.css`, so they change with the app and are never drawn by hand. The banner moves once and then rests; a reader who asks for less motion gets the still picture. The screenshots are the real app: `pnpm readme:shots` in `apps/desktop` takes them, light and dark.

On Home the arm is part of the page: it scrolls with it and goes under the bars that lie over it.

The tag on the arm has room for a few words, so it names files without their folders ("Move tickets.pdf into Bookings"). The whole paths are on the card in Approvals, where the answer is given.

## Look

In the desktop app, Settings, General sets how the window looks. Each choice is applied at once and kept in the app's settings file.

| Setting | Choices | What it does |
| --- | --- | --- |
| Movement | Lively, Still, Simple | Still draws the arm and moves nothing. Simple has no arm and no movement. Both set every duration to 0. |
| Text size | Medium, Large, Larger | the type sizes, the hit target and the chips |
| Colours | Same as your system, Light, Dark | the theme; the half-inked disc in the title bar changes it too |
| Spacing | Roomy, Compact | the larger steps of the space grid and the height of the menu |
| Language | Same as your system, or one of fifteen | the texts of the window, which opens again; the side panel and the chip follow it |

All but the language are the attributes `data-motion`, `data-text`, `data-theme` and `data-spacing` on the page's root; `design/tokens.css` holds their values. Reduced motion in the system's settings wins over Lively.

## Components

### The desktop window

- The window has its own title bar, 50 px high: the mark and the name, the connection in words, light or dark, and the minimize, maximize and close drawings from the glyph set. Its empty part moves the window and a double click fills the screen. The close button does what Alt+F4 does.
- The menu has five places: Home, Approvals, History, Folders and Settings. Everything that is set once or looked up now and then is a row on Settings, with a sentence on what is there, and its page has a way back at the top. A count beside Approvals says what waits; one beside Settings says which programs run.
- Home answers one question, "is something waiting for me?", in its headline, with one button when there is. Under it: what runs now, the last three tasks, something to try while there are none, each chat's access, and the connection's details folded away.

A newer version is one line on Home with one button, and everything else about it is under Settings, About.
It never takes the arm, which is for questions of the AI only. The installers' pictures are drawn by
`design/installer/render.mjs` from the same arm, flat, with no text in them.

### Tool card

A card for a move that needs approval, from top to bottom (the spine runs down the whole left edge):

| Row | Content in the example |
| --- | --- |
| Header | move glyph, "Move or rename", chip "needs approval" |
| Summary | "Move report.pdf to ~/Documents/Reports/report.pdf" |
| Body | none until the call has a result |
| Raw | text button "View raw" on the right |

In the side panel the approve and deny buttons sit in the approval prompt (below), not in the card itself.

- Header row: tool glyph (`--gm-icon-sm`, `--gm-text-muted`), tool name (Text 600, `--gm-size-sm`) and the status chip on the right.
- Summary line: the engine's one-sentence summary of the call in Text, with paths written with the system's separators.
- Body by output type: diff, a list of paths, a plain-language error, or raw text. (A terminal view, a thumbnail grid and a before-and-after list are not built yet.)
- Cards do not collapse. In the desktop app a done step keeps **Undo this step** on its header row; the side panel offers **Undo this task** for the whole task.
- "View raw" is a text button at the bottom right. It shows, in place, the call as Galamay read it (`id`, `tool` and `args` as compact JSON), in Mono, read-only.

### Approval prompt

- It lives in the task's section of the side panel, above the task's cards, not in a modal. It has a 1.5px keyline edge and `--gm-elev-raised`, and it is the only raised thing on the panel.
- It opens with one sentence in Text at `--gm-size-lg` that says exactly what will happen, with counts and places: "Move 214 files from Downloads into 6 folders." It never says "The AI wants to".
- Buttons name the action: **Move**, **Delete**, **Replace file**, **Create folder**, **Create file**, **Copy file** (or **Allow this change**), never "OK", "Yes" or "Approve". Only calls that change files ask for approval, so the approve button is always madder. **Deny** is an outline button beside it. Remembering the answer for the rest of the task is a separate choice that is never pre-selected: an unticked box, "Also allow for this task", in both apps.
- Deletes and overwrites use hold-to-approve (see Motion). Enter never approves them with a single press.
- A request with more than one change adds **Allow all N changes** and **Deny all N** below the cards. From three simple changes on (one folder made, or one file copied or moved without replacing anything, which can be undone), each of them is one row with its whole paths, **Allow** words and **Deny**; what they share, the reason included, is said once above, and a row with another reason shows its own. A row is locked until it was on screen, as a card is. (The batch sheet below is not built yet.)

### Batch preview sheet

Not built yet.

- A sheet that rises from the bottom of the side panel (`--gm-radius-lg` top corners). Items are grouped by destination with counts ("Images: 88"). Each group shows its first 5 items and "Show all 88".
- Every row is before-and-after in Mono, with the part of the path that changes set in `--gm-accent` (text, not fill).
- Rows can be unticked, and the approve button count updates live ("Move 211 files").

### Diffs

- Mono, `--gm-size-mono` / `--gm-leading-mono`, on `--gm-sunk`.
- Added lines use `--gm-diff-add-bg` with `--gm-diff-add-fg` text, and removed lines use `--gm-diff-del-bg` with `--gm-diff-del-fg`. Each line keeps its `+` or `-` at the start, so colour isn't the only signal.
- In the desktop approval, each line also carries a word for screen readers ("Added", "Removed"), line numbers are shown faint, and a gap between changed parts is one italic muted line.
- Not built yet: the `-word` fill for changed words inside a line, the before-and-after list for renames and moves, and thumbnails for binary files.

### Status chips

Height `--gm-chip-height` (28px), radius `--gm-radius-sm`, padding `0 var(--gm-space-3) 0 var(--gm-space-2)`, `--gm-size-xs` Text 600, `-fg` on `-bg`. The glyph (`--gm-icon-sm`, the 16 px drawing) comes first, then the word. States still in progress sit in the brush ring; settled states are a solid seal with their mark carved out (see Icons below).

| Status | Glyph file | Glyph | Word |
| --- | --- | --- | --- |
| waiting | `waiting` | brush ring with three small suckers | waiting |
| approval | `needs-approval` | brush ring with one large sucker in its mouth | needs approval |
| running | `running` | the open loop of the arm, in from a hairline, out to a fine tip | running |
| done | `done` | seal with the check carved out | done |
| failed | `failed` | uneven ink blot with "!" carved out | failed |
| blocked | `blocked` | seal with a road bar carved across (in blue) | blocked |
| paused | `paused` | brush ring with two cut bars | paused |

The side panel puts the task first: what is set once is in the settings view, behind the one button in the header, and how Galamay works here is one quiet line under the task.

Other words use these palettes: "stopped", "skipped" and "ended" use the `stop` glyph on the `paused` palette; "denied" and "undone" use their own glyphs on the `waiting` palette; "undoing" uses the `running` palette and "not finished" the `waiting` palette.

The chip the extension puts in the provider's page shows the Galamay mark alone while nothing goes on, else the mark, the glyph and one word (working, needs approval, paused, done, failed, not sent, not in use, not connected, needs you, file waiting), with the to-do counts ("3 of 7") and a short line when there are any; it is hidden while Galamay is off. It is the one part of the page that takes the pointer: a click opens the side panel, and while a task goes on a Stop button stands at its end. `done` has the look of `idle` with the done glyph, until the next message. `not connected` takes the place of idle once the app has been away for 3 seconds, since a message sent then goes out without Galamay; it has the look of paused too, and its second part is the one thing to do ("Open the Galamay app.", "Pair with the Galamay app.", or "Galamay needs an update."). When the extension was reloaded, updated or removed under an open page, the chip stays with that word and "Reload this page to use Galamay here" as its second part, where Galamay was in use. `needs you` is put up by the page itself while the site waits for the user (a bot check, a question, a message limit, a sign-in), with the reason as its second part; it has the look of paused. `file waiting` is put up by the page too, while a file the user attached may be in the message box, with fixed words as its second part; it has the look of paused. It never shows local file names or content. Unlike the panel chips it has a `--gm-border-hair` edge in `--gm-line-strong`, an opaque status background and the `--gm-elev-raised` shadow, so it reads on light and dark chat pages and text under it cannot show through. After 4 seconds with no change of its word it fades to 55 percent; a change of word, or the pointer over it, brings it back to full (with reduced motion there is no fade, only the two states).

### Hidden and look-alike characters

Text that came from the AI, the engine or the disk (paths, summaries, reasons, errors, raw text) is only ever put on the page as text, never as markup. Characters that cannot be seen, or that change the reading direction, are shown as escapes `\u{X}` (X in uppercase hexadecimal) instead of as themselves: controls, format characters (direction controls, zero-width characters, the byte order mark, the soft hyphen, tags), the line and paragraph separators, the blank-looking letters U+115F, U+1160, U+3164, U+FFA0 and U+2800, the variation selectors and every other character Unicode draws as nothing (but for the one selector that picks a symbol's emoji form), a fourth or later combining mark in a row, and an unpaired surrogate. Line breaks and tabs in prose are kept for layout. The engine writes the same escapes into its own text (`docs/protocol.md` section 7 item 11), and both apps recognise those and mark them the same way.

- An escape is set apart as its own span: Mono at the regular weight, `--gm-accent` on `--gm-accent-tint`, a 2px radius, with the tooltip "A hidden character, shown as its code". It is madder because it is a warning: the name is not what it looks like.
- A path shown on its own line or in a path box is isolated from the text around it and always reads left to right, and the escapes inside it keep a direction character from reordering it.
- The text face is part of this: Atkinson Hyperlegible keeps look-alike letters and digits apart (see Typography).

### Notices

A notice reports something that did not happen, an error, or a plain note. It sits on `--gm-sunk` with a 3px left edge: `--gm-text` for a notice that needs attention (announced as an alert), `--gm-line-strong` for the others (announced as a status). It opens with its fixed words in Text 600, followed by the message as safe text. The glyph, its colour and the opening words come from one table per app, never chosen freely:

| App | Kind | Glyph | Glyph colour | Opening words | Edge |
| --- | --- | --- | --- | --- | --- |
| desktop | `failed` | `failed` | `--gm-status-failed-mark` | "Not done." | `--gm-text` |
| desktop | `done` | `done` | `--gm-status-done-mark` | "Done." | `--gm-line-strong` |
| desktop | `note` | none | none | none | `--gm-line-strong` |
| extension | `not_done` | `failed` | `--gm-status-failed-mark` | "Not done." | `--gm-text` |
| extension | `app_error` | `failed` | `--gm-status-failed-mark` | "The app reported an error:" | `--gm-text` |
| extension | `not_passed` | `failed` | `--gm-status-failed-mark` | "Not passed on." | `--gm-text` |
| extension | `not_read` | `blocked` | `--gm-status-blocked-mark` | "Not read." | `--gm-text` |
| extension | `shortened` | none | none | "Shortened." | `--gm-line-strong` |
| extension | `note` | none | none | none | `--gm-line-strong` |

The extension's `note` is for something that did not go wrong, such as an answer that came after the same request was answered in the desktop app ("This was already answered, perhaps in the Galamay app. Nothing was changed."). A notice about a task goes once the task moves on; it never outlives what it was about.

The desktop table is `NOTICE_LOOK` in `apps/desktop/src/lib/text.ts`; the extension's is `ALERT_LOOK` in `apps/extension/src/ui/lib/text.ts`. A desktop notice can also carry a **Dismiss** text button.

### Questions in the desktop window

A question that stops the user, such as what closing the window should do, is a raised panel over a `--gm-bg` scrim at 0.72 opacity, never a system dialog.

- It always has a way back: a **Cancel** text button at the end of the button row, and Escape, both of which close the question and change nothing.
- The buttons name what happens (**Keep running in the tray**, **Quit Galamay**). The first is the one that can be undone, in ink, and takes the focus; the other is an outline button.
- Keeping the answer is a separate choice that is never pre-selected: an unticked box ("Remember my choice and stop asking"), which says where the choice can be changed later.
- Every answer kept across restarts has a control in Settings, the last place of the menu, so nothing the user chose once is out of reach.

The same way back holds for the smaller questions in the desktop app (an inline confirmation, the line that asks about a dropped folder): Escape, while the focus is in the question, is the same as its Cancel, and the focus then goes back to the button that asked. A question that opens takes the focus on its safe choice, or on its first choice when nothing is chosen yet.

### Copy

- A **Copy** text button, never a glyph: the set's `copy` glyph means the file-copy tool, and two meanings must not share a drawing. Its accessible name says what it copies ("Copy the pairing code").
- After a click it says **Copied** beside itself in `--gm-text-muted`, announced as a status, for two seconds; **Not copied** for four if the window's browser engine refused the write. Copied means the write was accepted; it is not read back. Nothing else moves.
- What is copied is the text as shown, whole: a path that is cut on screen is copied in full, and a hidden character is copied as its escape, never as itself.

### Approval mode in the desktop app

- Settings, Permissions lists the four modes as choices, strictest first, each with one short line, then what always asks and one line on what holds in every mode. "The exact rules" opens the full wording of each.
- Going down applies at once, and so does going up while the raise would let no waiting change run. A raise that would let waiting changes run asks first in the style of the close question, with the focus on **Cancel**, an ink button, and the raise as an outline button: nothing that asks less is the default. The question says how many of them will run at once.

### Notifications

A notification from the desktop app says only what needs the user, in one plain sentence with a count ("2 requests wait for your answer."), never a file or folder name, and opens the place where it is answered. It is announced once for each rise in the count, never repeated for what is already there, and Settings can turn it off.

News of a task is one plain sentence with no request and no path ("The AI finished a task."), only for one that ran more than 30 seconds or paused, and opens Home. The first time the window goes to the tray, one notification says that Galamay is still running; it is never repeated.

Notices about the AI's processes follow the same rule: the engine's sentence, only for a background program that failed, which names it by its program, for a build tool also the command, and its id ("npm run dev (p3) exited with code 1."), never an option or a path, and no other word of the line.

### Commands and processes in the desktop app

- A command's approval leads with "Run a command." and the sentence that commands are not limited to granted folders, can use the network and cannot be undone. Program, each argument and the exact line are shown whole, in mono; nothing is cut.
- Turning commands on for a folder, stopping a process and clearing logs each ask in the inline confirmation style, safe choice first. Quitting while processes run asks in the close-question style, focus on Cancel.
- Output is mono on `--gm-line`-bordered paper, 320 px high, newest at the bottom; error-stream lines carry a faint "err" and a screen-reader word, not only a colour.
- Elapsed time ticks once a second in plain units ("running for 1 min 5 s").

### Tool servers in the desktop app

- One page, Tools: one grid with one card for each connection, added or not. A card has the name, what it is for in a few words, one switch, and one line of how it is doing in plain words with the one button that fixes it. Everything else is behind one closed "Details". What is added comes first, then the programs found on this computer; the order holds while the page is open, so a card never moves from under the hand that switches it.
- The ready-made list is `apps/desktop/src/lib/ready-servers.ts`; a program goes in only with the command its own maker gives, and with its usage reports off where the maker offers that.
- What a server says (its own name, its tools' descriptions, whether a tool only reads or may destroy) is always introduced as the server's words ("The server says: ..."), in plain text, never as Galamay's. Nothing is said for a server that said nothing.
- Switching a program on the first time asks in the inline confirmation style, with the whole command line and "Galamay will start this program with your rights each time it runs."; "Allow without asking" for a tool asks the same way and names what it gives up.
- Pasted text can come from anywhere: before it is saved, every command line, argument, folder, address, entry and header is shown. Only secret values wait to be asked for; a value typed for one server goes to no other.
- A server tool's approval shows the arguments whole in mono on `--gm-sunk`, under the sentence that Galamay does not control the tool.

### Keyboard in the desktop app

Ctrl+1 opens Home, Ctrl+2 Pairing, Ctrl+3 Folders, Ctrl+4 Approvals, Ctrl+5 History, Ctrl+6 Settings, Ctrl+7 Processes, Ctrl+8 How to use Galamay and Ctrl+9 About, with the focus on the page's heading (no focus ring on a heading). Settings lists the keys under "Keyboard".

### Fields and drop-down lists

A text field for a path is set in Mono; a field for words (the History filter) in Text. A drop-down list has the box of a text field (`--gm-sunk`, a hairline `--gm-line-strong` border, `--gm-radius-sm`, `--gm-hit-min` high) and the drawn `expand` glyph at 16 px at its right, as a mask in `--gm-text-muted`.

### Check boxes and choices

- The shape says how many can be chosen. A check box, where several can be ticked, is a square with `--gm-radius-sm`. A radio, where one of a group is chosen, is round, so a choice of one is never mistaken for a list to tick.
- Both have a 1.5px `--gm-line-strong` border on `--gm-surface` and are never pre-filled in madder. Chosen, the box or the ring fills with `--gm-text`.
- The tick of a check box is the drawn `approve` glyph at 16 px (`approve-16.svg`), used as a mask in the ground colour `--gm-bg`, so it is carved out of the ink in both themes.
- A chosen radio shows a round 8px dot in `--gm-bg`: a ring that fills, like a sucker that grips.
- Disabled, either loses its fill and its border turns dashed.
- Sizes, the same in the desktop app and the extension: a check box is 20px, so the 16 px tick has room, centred on the first line of a small label (18px); a radio is 18px.

### Icons

The UI glyphs live in `design/icons/out/`, two SVGs per glyph (`<name>.svg` and `<name>-16.svg`), each a single filled path on a 24-unit grid. They are drawn in Blender (`design/icons/galamay-icons.blend`, authored by `design/icons/author_icons.py`) in the app icon's hand, cut like a block print rather than outlined:

- Strokes enter as a hairline and swell, like the arm's root or a gouge going in, then lift off to a fine tip or end in a square cut. Almost no stroke is the same width end to end (the exceptions are the settings slider tracks and, at 16 px, the gouged lines in file and delete).
- Objects (folder, file, page, bin, pencil) are solid shapes. Corners are cut straight, not rounded; the top-left corner of a container stays sharp. Parts are separated by a carved gap (the folder's front, the pencil's point), and marks are carved out of the ink (the plus in mkdir, the check in scope).
- Dots are suckers: a disc with a pale centre at 24 px, a plain disc at 16 px (list, waiting, needs-approval, settings).
- The arm's curl means motion or return, and only that: undo, undone, move, history and running. Arrowheads are cut wedges at the end of the arm.
- Status has two forms. In progress (waiting, needs-approval, paused, tainted) is the brush ring, pressed heavier at the bottom. Settled (done, failed, blocked, denied, undone) is a solid seal with its mark carved out; failed is an uneven blot instead of a seal. Running is the loop alone.

`design/icons/contact-sheet.png` shows every glyph at 16, 20 and 24 px on both grounds, and a last row puts six glyphs beside the 32 px app icon.

| Group | Glyphs |
| --- | --- |
| Tools | folder, file, read, list, write, copy, move, delete, mkdir |
| Actions | approve, deny, undo, stop, view-raw, pair, settings, history, scope, close, expand |
| Window and menu | home, chats, tools, win-min, win-max |
| Status | waiting, needs-approval, running, done, failed, blocked, denied, undone, paused, tainted, connected, disconnected |

Sizes. Use only `--gm-icon-sm` (16px), `--gm-icon-md` (20px) and `--gm-icon-lg` (24px). Never scale a glyph to another size, and never below 16px.

The 16 px drawing. Every glyph has a second drawing, `<name>-16.svg`, with most of its solid shapes and carved gaps snapped to whole pixels at 16 px, heavier strokes and fewer details (no pale sucker centres, no pencil line). Use it at `--gm-icon-sm`, which includes every status chip. Use `<name>.svg` at 20 and 24 px.

Colour. Inline the SVG (or use it as a CSS mask) so `fill="currentColor"` follows the CSS `color`. Set `color` from role tokens only, never a hex value and never a colour inside the SVG:

| Glyph | Colour |
| --- | --- |
| Tool glyphs in lists, cards and the batch sheet | `--gm-text-muted`, or `--gm-text` when the row is selected |
| Action glyphs in buttons | the button's own text colour |
| delete, deny | the colour of the button they sit in; madder (`--gm-accent`) only on the confirm button of a delete |
| Status glyphs in chips | the chip's `--gm-status-*-fg` |
| Status glyphs outside chips | `--gm-status-*-mark`, or `--gm-text-muted` |
| denied, undone | `--gm-text-muted` |
| tainted | `--gm-status-approval-fg` |
| connected, disconnected | `--gm-status-done-fg`, `--gm-text-muted` |

Status is never a glyph alone. Every status glyph sits next to its word (the Word column under Status chips, or "denied", "undone", "tainted", "connected", "not connected"). In a notice the word is its opening words from the Notices table: the `failed` glyph sits next to "Not done.", for example. Action glyphs that stand alone in an icon button carry an `aria-label` and a tooltip with the same word; delete and deny always show their word.

Meanings that sit close together get different drawings:

| Glyph | Drawing | Not to be confused with |
| --- | --- | --- |
| delete | bin with the lid lifted: files go to the recoverable trash | close, deny |
| deny | the action: two heavy gouge cuts crossed, ends cut square | close (light, small, thinning X) |
| denied | the result of deny: its cross carved into a seal | failed (blot with "!"), blocked (seal with a bar) |
| blocked | a rule said no: a road bar carved across a seal, in blue | denied |
| pair | the action: two brush rings through each other | connected |
| connected / disconnected | a chain of two links made / pulled apart, with the cut ends marked at 24 px | pair |
| undo / undone | the arm with a cut head / the same arm carved into a seal | history (the arm round a dial) |

To change a glyph, edit `design/icons/author_icons.py`, then run:

```
blender -b --factory-startup --python design/icons/author_icons.py -- design/icons/galamay-icons.blend
blender -b design/icons/galamay-icons.blend --python design/icons/export_icons.py
python design/icon/strip_metadata.py design/icons/galamay-icons.blend
```

The last line takes your folder names out of the file.

Look at the result at 16, 20 and 24 px on both grounds before using it. Do not hand-edit the SVGs.

## Never do

- Purple-to-blue gradients, glassmorphism, blur, glow, or soft drop shadows.
- Sparkles, stars, magic wands, robots, brains, neural-net nodes or chat bubbles to mean "AI". The product is the hands, not the mind.
- The mark on a rounded-square tile, or as a letter in a shape.
- Pills, toggles shaped like pills, or circles used as decoration. A circle in the UI is a sucker, a status glyph, part of a glyph or a radio.
- Spinners, skeleton shimmer, typing dots or confetti. Running is the spine wave, and success is the chip turning `done`.
- Colour as the only signal for a status or a diff line.
- Madder on anything that doesn't change files (the escapes of hidden characters and the selection tint are the only exceptions, see Colour), and blue on anything that isn't a block.
- Fraunces under 20 px or inside dense UI. Default system fonts on grey.
- Approve buttons that say "OK", "Yes" or "Approve", approvals pre-selected, or single-key approval of deletes.
- Icons from a stock pack. UI glyphs come only from `design/icons/out/`, drawn in Blender in the app icon's block-print hand. A glyph that is missing gets drawn there, in the same hand.
- Local file names or content anywhere inside the provider's page.
- Emoji, anywhere: in UI text, labels, empty states, notifications, release notes, code comments or docs. Use a word or one of our own glyphs instead.
- Anything that makes the product look AI-made: sparkle or star glyphs, "magic" wording, gradient text, glowing borders, decorative symbols used as bullets or headings, and template layouts such as a centred hero with three feature cards. Write plain prose and plain tables.
