# Text — confirmed

`tools/assets/text.py` decodes all of the game's text that uses the font;
`make extract` writes `extracted/text/pages.json` (git-ignored: game
content). Nothing is left undecoded.

## Encoding

One byte per character; the tile drawn is code + `$10` (plus the
caller's attribute word), so the font sits at tiles `$10`–`$3F`.
`$FF` is a space (sign-extended, tile `$0F`).

| Codes | Characters |
|---|---|
| `$00`–`$09` | 0–9 |
| `$0A`–`$23` | A–Z |
| `$24`–`$2F` | `?` `!` `.` `,` “ ” `-` `:` `;` `'` × · |

The punctuation was read from the font tiles in VRAM during the opening
scene (emulator; `LibretroHost.vram()`), not guessed from context.

## Story and credits pages

`TextPages` (`$057D76`): 35 pointers. `PrintTextPage` (`$0590BC`; d3 =
page, d2 = lines − 1, d0 = VDP address, d6 = attribute) writes 37
characters per line straight to the VDP; `PrintTextPage4` (`$0590B6`)
prints 4 lines with attribute `$2000`. Story scenes use 4-line pages (pages
1–4 the Vera City introduction, 30–34 the hooded figure in the opening
castle scene; callers `$00678C`…`$009E0C`). The credits (`$008B98`) print,
for each of the 14 byte pairs at `CreditsOrder` (`$058978`), a 1-line
title page and a 2-line names page. Page 0 is blank.

## Between-level and practice messages

Bank `$07` prints text records with `PrintTextRecord` (`$07C156`): long
VDP address, word columns − 1, word rows − 1, word added to each signed
byte (attribute and offset: `$6010`/`$E010` with the codes above, `$8000`
with codes stored + `$10`), then the bytes, rows two cells apart. There
are 19 records, every one the code refers to: the try-again and
directional-control prompts, the score and bonus labels, the eight gem
messages (table `$07AACE`), the door prompts (table `$07AB68`, 10 entries
naming 7 records) and the Practice-mode ending.

## Not text

The HUD labels and the title/options screens are drawn from tile maps and
art, not from these encodings (e.g. the HUD strip at `$009A70` stores tile
numbers directly).
