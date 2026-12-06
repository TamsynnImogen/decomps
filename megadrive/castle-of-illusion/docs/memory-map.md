# ROM and RAM maps

Summary of what is known. The authoritative list of names is
`analysis/symbols.toml`; this page explains the layout. Confidence levels
per docs/methodology.md.

## ROM ($000000–$07FFFF, 512 KiB)

Coverage below is from the tracing analyser (`build/disasm_report.json`):
bytes reached as code / bank size.

| Range | Content | Evidence |
|---|---|---|
| `$000000–$0000FF` | 68000 vectors | confirmed |
| `$000100–$0001FF` | cartridge header | confirmed |
| `$000200–$00043F` | reset, boot, `MainLoop`, `GameStateTable`, trampolines | confirmed |
| `$00044C–$0004C9` | RAM vector stubs (copied to `$FFFF60`) | confirmed |
| `$000400–$007FFF` | main program: objects, gameplay (89% traced as code) | disassembled, mostly unnamed |
| `$008000–$00FFFF` | engine: VDP/DMA helpers, game states, VBlank/HBlank, RNG, raster scene (73% code) | partly analysed |
| `$010000–$0144AB` | more object/gameplay code (48% traced so far) | disassembled, unnamed |
| `$016B80` | pointer table used by `LoadDynamicArtDC00` | strong |
| `$018000–$057FFF` | no code reached; presumably graphics, maps, level data | unknown |
| `$058994–$059101` | code island (called from objects) | disassembled |
| `$06D52A–$06D78D` | code island | disassembled |
| `$070000–$077FFF` | sound data bank (Z80 window `$8000`): music table at `$07008D`, songs, voices | strong |
| `$0784B0–$079F84` | Z80 driver images and mailbox init (docs/sound.md) | confirmed (load procedure), matching Z80 build |
| `$079EE0–$07FE6B` | code bank: Z80 loader, game-state handlers 12–19 (`$07A000+`), routines near `$07FC00` (bit-stream/decompression-like, not yet analysed) | disassembled |
| `$07FE6C–$07FFFF` | `$FF` padding | confirmed |

## Work RAM ($FF0000–$FFFFFF, 64 KiB)

Addresses at `$FF8000` and above are mostly accessed with absolute-short
addressing (`($xxxx).w`, sign-extended to `$FFFFxxxx`).

| Address | Name | Notes | Confidence |
|---|---|---|---|
| `$FF9000` | — | per-line plane A V-scroll table (raster scene) | confirmed |
| `$FF9180` | — | per-line plane B V-scroll table | confirmed |
| `$FF9810` | `HBlankLine` | line counter, stops after `$C0` | confirmed |
| `$FF9812` | `HBlankStagedVScroll` | pair written on the next H-int | confirmed |
| `$FF9816` | `HBlankCursor` | pointer into `$FF9000` | confirmed |
| `$FF981C` | `RasterSceneActive` | enables H-int via VBlank epilogue | strong |
| `$FFD000` | `ObjectSlots` | 48 × `$40` bytes | strong |
| `$FFDC00` | `PlayerObject` | the player's slot, type 1 | confirmed (emulator) |
| `$FFDC40` | `ObjectSlotsB` | 15 × `$40` bytes | strong |
| `$FFE800` | — | display queue (flagged slots), word pointers | strong |
| `$FFE880` | — | display queue (others), word pointers | strong |
| `$FFEC00` | `HScrollBuffer` | per-line H-scroll, DMA to VRAM `$BC00`/`$AC00` | strong |
| `$FFF224` | — | VDP command scratch long used by every DMA | confirmed |
| `$FFF28A/E` | `DisplayQueue…Ptr` | queue write pointers | strong |
| `$FFF300` | `GameState` | byte offset into `GameStateTable` | strong |
| `$FFF302` | `VBlankMode` | 0–6 | confirmed |
| `$FFF304` | `VBlankTimer` | countdown | strong |
| `$FFF306` | `FrameCounter` | per serviced VBlank | strong |
| `$FFF308` | `JoyHeld` | pad 1, SACBRLDU, active high | confirmed |
| `$FFF309` | `JoyPressed` | newly pressed this frame | confirmed |
| `$FFF310` | `PlayerInput` | word: held/pressed after swap + button mapping | confirmed |
| `$FFF370` | `LagFrameCount` | per unserviced VBlank | strong |
| `$FFF400` | `VBlankPending` | main loop ↔ VBlank handshake | confirmed |
| `$FFF403` | `PaletteDirty` | bit 0 | confirmed |
| `$FFF404` | — | bit 0: dynamic art pending | strong |
| `$FFF406` | `PlayerPhysicsFlags` | bit 3: lower falling gravity | tentative |
| `$FFF41E` | `OptionsCursor` | options row | confirmed |
| `$FFF41F` | `SoundTestIndex` | 0–$18 | confirmed |
| `$FFF441` | `InputSwapFlags` | bit 0 up/down, bit 1 left/right | strong |
| `$FFF500` | `SpriteTableBuffer` | 80 sprites × 8 bytes | confirmed |
| `$FFF780` | `PaletteBuffer` | 64 colours | confirmed |
| `$FFFA80/84` | `PlaneA_VScroll` / `PlaneA_CameraX` | | strong |
| `$FFFAC0/C4` | `PlaneB_VScroll` / `PlaneB_CameraX` | | strong |
| `$FFFF00` | `RandomSeed` | | confirmed |
| `$FFFF04` | `TopScoreMaybe` | 50000 at cold boot | tentative |
| `$FFFF08/0A` | `VDPReg1DisplayOff/On` | NTSC/PAL variants | confirmed |
| `$FFFF0C` | `HardwareVersion` | | confirmed |
| `$FFFF0D` | `Difficulty` | 0 Normal, 1 Hard, 2 Practice | confirmed |
| `$FFFF0E` | `ControlConfig` | jump on C / A / B | confirmed |
| `$FFFF60` | `RamVectors` | 21 × 6-byte jmp stubs | confirmed |
| `$FFFF00` (top) | stack | SSP starts at `$FFFF00`, grows down | confirmed |

Survives a warm reset: `$FFFB00–$FFFF3F` (not cleared on that path).

## VRAM layout (from DMA destinations)

| VRAM | Use | Confidence |
|---|---|---|
| `$0800` | 32 tiles streamed for the player (`LoadPlayerArt`) | strong |
| `$A800` | sprite attribute table (VBlank modes 0,1,4,5) | confirmed |
| `$AC00` | H-scroll table (full-screen values every frame; per-line in mode 4) | confirmed |
| `$B800` | sprite attribute table (modes 2,3) | confirmed |
| `$BC00` | H-scroll table (modes 2,3) | confirmed |

The plane name-table addresses come from the VDP register table at
`$00ACC6` and per-state setup; not yet tabulated.
