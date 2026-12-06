# Assets: compression, palettes, inventory

## Formats — confirmed

The game uses two general-purpose compression formats. The names are
the ones the Mega Drive community uses for them; the implementations in
`tools/assets/compression.py` were written from this game's routines and
are checked byte for byte against those routines running on an emulated
68000, for **every** block in the inventory
(`tests/regression/test_compression.py`).

### Nemesis (tile art)

Decoders: `NemesisDecToVDP` `$07FBAE` (writes longs to the VDP data port;
the caller sets the VRAM address first) and `NemesisDecToRAM` `$07FBC0`
(writes to `(a4)+`).

* Header word: bit 15 = XOR mode (each 8-pixel row is XORed with the
  previous output row), bits 0–14 = number of 8×8 tiles.
* Code table, until `$FF`: a byte with bit 7 set selects the pixel value
  (low nibble) for the following codes; otherwise the byte gives
  repeat count − 1 (bits 4–6) and code length (bits 0–3, 1–8), followed by
  the code itself. `NemesisBuildCodeTable` `$07FC9C` expands it to a
  256-entry lookup at `$FFF880`.
* Bit stream, MSB first: a code, or `111111` followed by a 3-bit repeat
  count and a 4-bit pixel value given inline. Pixels fill 4bpp rows of
  8; the row writers are reached by `jmp (a3)` (`$07FC70`–`$07FC9B`, one
  per output mode).

### Enigma (tilemaps)

Decoder: `EnigmaDec` `$07FCEE`; a0 = data, a1 = output, d0 = a base value
added to every entry. Leaves a0 just past the data, word aligned.

* Header: index width in bits (byte), attribute mask (byte; bits for
  priority, palette high, palette low, V-flip, H-flip), start of the
  incrementing value (word), common value (word).
* Commands (MSB-first bit stream, each with a 4-bit count n, written n+1
  times): `00` incrementing value, `01` common value, `100` one inline
  value repeated, `101` inline value incrementing, `110` inline value
  decrementing, `111` n+1 separate inline values; `111` with n = 15 ends.
* An inline value reads one bit for each attribute in the mask, then the
  index bits. **Quirk:** the palette bits are *added* (`addi.w #$4000`,
  `#$2000`) rather than ORed, so a base value with palette bits set carries
  into the priority bit. The model reproduces this.

### Palettes

`LoadPalette` `$00CF3E` (into `PaletteBuffer`, `$FFF780`) and
`LoadPaletteTarget` `$00CF44` (into `$FFF800`) read a sparse list of
words; each word holds one colour and its destination index in the bits
colours do not use (see `tools/assets/palette.py`); bit 0 marks the last
word. Verified by ROM execution on all 32 lists referenced directly
by code.

Colour conversion to RGB currently uses a linear scale (step × 36). Real
hardware output is non-linear; pick a measured table before shipping
"accurate" colours in the engine.

## Inventory

`tools/assets/inventory.py` finds blocks and records why each is believed
to be one:

| Evidence | Meaning |
|---|---|
| `call` | loaded into a0/a1 by `lea` just before a call to the decoder |
| `table` | listed in a table the game walks: `ArtLists` `$003D1C` (tile sets per level/round), the map table ending at `$00E55A`, `DemoMapPointers` `$009942`, the `LoadIndexedArt` table (`$00A950`+8i, VDP) and the `LoadIndexedRamArt` table (`$00E4C6`+8i, RAM; zero entries are unused slots) |
| `scan` | some pointer in the ROM targets it *and* it passes a strict Nemesis check (prefix-free code table, exact tile count). Enigma has no comparable check, so Enigma blocks are only listed with `call`/`table` evidence |

Current result: **155 Nemesis blocks (242,793 bytes), 74 Enigma
(51,698 bytes), 36 palettes**, no overlaps. With the 73,978 bytes of
traced code, about 72% of the ROM is now classified.

Not yet covered: uncompressed art (for example the player's frames,
streamed by `LoadPlayerArt` from the table at `$016B80`), sprite mappings,
animation scripts, level layouts and object placement, collision data,
palettes loaded by indexed `lea (tbl,pc,dn)` forms, sound data.

## Extraction

```sh
tools/assets/extract.py                # -> extracted/ (git-ignored)
tools/assets/extract.py --palette 0694EA:0
```

Writes tile sheets (PNG, grey or one chosen palette line) and raw 4bpp
tiles, tilemaps as JSON entries (tile, flips, palette line, priority),
palettes as JSON + swatches, and `manifest.json` with ROM offsets,
formats, evidence and SHA-256 of every output. Same ROM in → identical
files out. The output is the game's content: keep it local.

## Levels (from ArtLists and the demos)

`CurrentLevel` (`$FFFF44`) selects the `ArtLists` group and
`CurrentRound` (`$FFFF46`) the entry within it. Observed: level 0 =
forest (new game starts at 0/0), level 1 = toy level, level 4 =
clock-tower level (from the three attract demos; `DemoIndex` `$FFFF48`).
There are six groups; levels 2, 3 and 5 have not been seen yet.
