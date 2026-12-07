# Progress

Last updated: 2026-12-07. Supported ROM: USA/Europe rev 00,
SHA-256 `2d535ff7eda650a64a9093ba6fabf8d5ac87801b898a76b591db41a1c8e47c4f`.

## M7 complete, 2026-12-07

* The whole game runs natively: `make recomp` translates every routine
  from the user's ROM into Rust (generated into build/, never
  committed); the player is hand-translated; `coi` plays it in a window
  with sound (native/frontend). ROADMAP M7 lists the results and what is
  open.
* Frame snapshots of the original at every WaitVBlank (`make
  frame-snapshots`): all 33 recordings, 33,129 frames identical in
  registers, RAM, VRAM, CRAM, VSRAM and VDP registers (generated and
  hand-translated player); attract from power-on, 6,196 frames.
* Pictures: 2,939 of 2,940 sampled frames identical.
* Frames of time: a frame ends at WaitVBlank or after 14,360 translated
  instructions (measured from the original's loads); VBlank stays
  pending while masked. Loads now last 88/10/86/5 frames against the
  original's 88/11/86/7, and the same scripted input from power-on gives
  identical pictures at frames 2,000 and 3,900
  (tools/trace_analyser/native_vs_reference.py).
* Sound (`native/sound`): the game's Z80 driver on a Z80 interpreter
  with T-state timing, YM2612 and PSG synthesis. Against the original's
  recorded chip writes (attract, from power-on): YM2612 93.9% and PSG
  98.6% of register writes matched in order, the rest reorderings
  between the driver's two timer paths. Rendered sound against the
  reference core over 4,000 frames of title, intro and play: loudness
  envelope correlation 0.977, log-spectrum correlation median 0.873,
  level 0.92. Not bit-exact; see docs/native-engine-architecture.md,
  "Sound". Accepted as variance for now (user decision).
* Found on the way: the original's loads run with VBlank masked for up
  to 88 frames, at about 14,360 translated instructions a frame; the
  driver writes only 0 to the YM2612's SSG-EG registers in every
  recording.

## M7 started, 2026-12-07

* Decision: the native game state is the original's work RAM image;
  routines are hand-translated from the disassembly (no CPU/VDP
  emulation) and compared byte for byte with the ROM routine executed on
  the same RAM (docs/native-engine-architecture.md, "Game state",
  "Verifying translated routines").
* `make routine-cases` builds the cases: every in-round frame of the 33
  reference scenarios (27,477) plus 40,000 fuzzed states; the expected
  RAM comes from the ROM routine in Unicorn. Coverage of the ROM
  routine's reachable instructions is reported (build/m7/*.coverage.json).
* Player object (`native/gameplay/src/player.rs`: PlayerHandler and all
  it calls except the camera): 67,477/67,477 cases identical, none
  reaching an untranslated path; 2,201 of 2,361 reachable instructions
  executed (the rest: listed in ROADMAP M7; part of it is a static
  over-approximation through the shared jump at $00BEDE).
* Found on the way: Unicorn mis-decodes memory-form ASx/LSx (the one use
  in the ROM, $00BD7A, is now executed by routine_runner itself; test
  pins the bug); the animation compares at $00C4D6/$00C522 read stale
  bits of d1, which the translation models.
* Next: the camera ($00F6E4), then the object runner and object types.

## M5 complete, 2026-12-07

* Reference runs: 33 scenarios (attract, forest run and move set, the
  forest boss fight, the final boss, every stage idle) are recorded per
  frame from the user's ROM into build/reference; digests are committed.
  `make reference-check` re-records and compares (deterministic across
  runs). `reference_diff.py` compares another run field by field: the
  harness for the native gameplay work (M7).

## M3 and M4 complete, 2026-12-07

* M4 complete: `make extract` exports every round (maps, collision,
  objects, palettes, art loads, plane PNGs), enemy, boss and player
  sprites, all text, and every song and effect as WAV, all checked
  against the emulator (ROADMAP M4 lists what remains open).
* Collision: every type confirmed or explained. Type 7 (sinking) is used
  in toy round 1-1; 11/12 are water currents; 15 is a barrier only
  objects feel; 3, 16 and 17 occur in no map.
* Player/enemy interaction (docs/combat.md): hit boxes (`$0699CE`), the
  three per-enemy checks, bounce velocities and touch damage, tested on a
  forest mushroom.
* Bosses (docs/bosses.md): health byte, hit weights and end condition for
  all six. `boss_fight.py` beats each one in the emulator.
  Normal and Hard both checked.
  The 2-3 statue is beaten by kicking its frogs into it.
* Player states (docs/player.md): the 51-entry table mapped; trigger
  zones `$0F` (2-0 water) and `$8F` (3-1) transport the player
  (emulator).
* Regular enemies (docs/enemies.md): 31 types with rounds, points, the
  hit checks their code reaches and census speeds; bounce confirmed in
  the emulator for 8 of them.
  Patterns (state timings, projectiles) recorded with the player idle.

## M2 complete, 2026-12-07

* RAM symbols can carry a size; operands inside a sized structure print
  as `Name+offset` and count as named. Structures now named and sized:
  object slots, player slot, palettes, sprite and H-scroll buffers, plane
  scroll state blocks, block definitions, display and DMA queues, the
  per-round `$FF98xx` area (round flags, animation VRAM, scroll routine,
  palette-fade channels, round scratch). 282 of 428 locations, 1928 of
  2346 references (82%); the regression floor follows.
* The last six unknown object types are resolved: `$A9` is the hooded
  figure's talking mouth in the opening castle scene (seen on screen);
  `$5D`, `$60`, `$64` are stale table entries pointing into other
  routines; `$DF`/`$E0` are unused still frames of the 2-3 statue boss.
  Open: why forcing `$5D`/`$60`/`$61`/`$64` resets the game.

## Core systems (M2) and coverage (M5), 2026-12-06 (late)

* RAM: `tools/disassembler/ram_usage.py` lists every absolutely addressed
  RAM location with its routines and access forms. 105 of 428 named,
  1361 of 2346 references (58%); a regression test keeps the floor.
  Checked in the emulator: Score (`$FFF22C`, binary long) and ThrowItems
  (`$FFF320`) against the HUD. Found while doing it: the 20 RAM jump stubs
  had never been symbolised because `.w` operands need the sign-extended
  symbol address (`0xFFFFFFxx`).
* VRAM: both VDP register sets decoded (gameplay `$00ACC6`; story scenes
  `SetVdpSceneLayout`); plane A `$C000` and B `$E000` confirmed in the
  emulator cell for cell. docs/memory-map.md.
* Every object handler now has a code symbol (`ObjXX_…`) carrying the
  docs/objects.md confidence.
* Per-function understanding levels (`function_levels.py`, also in the
  build report): 1612 functions; 54 confirmed, 216 strong, 24 tentative,
  9 unknown, 1309 unexamined (82% of code bytes). The object handlers are
  small dispatchers; their state routines are mostly unexamined.

## Instruction-level traces (M5), 2026-12-06 (late)

* Hooked Genesis Plus GX core (`tools/build/setup_gpgx_trace.sh`) +
  `insn_trace.py`: PCs, registers, bus accesses. RAM identical to the
  reference core frame for frame.
* Dynamic coverage over the scenario and all stages: 58% of code bytes
  executed, nothing executed outside the static analysis.
* First finding: level loads run with V-interrupts off (register 1 =
  `$14` from the boot table), so the frame counter and RNG pause.
* Camera dead zone and plane B parallax modelled exactly (M3, docs/levels.md).
* Audio (M4): the trace core also reports YM2612/PSG writes; all 25
  sound-test entries recorded as VGM (build/, not committed); libgme
  render vs emulator audio envelope r = 0.968. Sequencer model from the
  song data: all 24,171 FM key-ons and 205,356 PSG tone writes over
  25 × 60 s exact.

## Native foundation (M6), 2026-12-06

* SDL3 3.2.8 built locally without root (`tools/build/setup_sdl3.sh`;
  ALSA/PulseAudio headers from Fedora -devel packages unpacked under
  build/). `coi-platform`: window + framebuffer presentation, keyboard
  and gamepad input, audio stream; headless test; on this machine the
  probe gets Wayland + PulseAudio.
* `coi-assets`: ROM identification, Nemesis, Enigma, palettes, tiles,
  hash-validated cache; all 261 inventoried blocks match the Python
  tools. Round recipes (`tools/assets/round_recipes.py`, addresses only)
  replayed against the ROM: all 58 planes match the Python static
  renderer. That static path had a bug (LoadIndexedRamArt takes packed
  indices; level 1 round 0 passes $0807), fixed.
* Zip mod packages (own zip/DEFLATE reader).
* `coi` frontend: round viewer at the NTSC fixed step; headless
  screenshot test.

## Completed

### Milestone 0 — foundation
* Repository structure, `.gitignore` excluding ROM/derived content,
  AGENTS.md / CLAUDE.md / README / ROADMAP / docs.
* Root-free toolchain: GNU binutils m68k 2.46 unpacked locally; Python venv
  with capstone 5.0.7, unicorn 2.1.4, pytest (`make setup`).
* `tools/rom_inspector`: SHA-256/SHA-1/MD5/CRC32, header fields, checksum,
  vectors.
* `tools/disassembler`: own MC68000 decoder, recursive-traversal analyser
  (jump tables, ROM→RAM mirrors, dispatch helpers), GNU as emitter.
* `tools/build/build.py`: regenerate → probe → assemble → link → compare →
  demote mismatches (none needed now).
* `tools/binary_compare`: sizes, hashes, first difference, regions, match %,
  region attribution via the label map.
* `tools/trace_analyser/routine_runner.py`: run single ROM routines on an
  emulated 68000.

### Milestone 1 — hardware and boot (static analysis complete for the paths below)
Documented in docs/hardware/boot-and-interrupts.md:
reset (cold vs warm boot), checksum, RAM clearing, RAM vector install,
VDP/port init, Z80 driver load, main loop + game-state table, frame
synchronisation, VBlank (7 modes and their DMA sets), H-interrupt per-line
V-scroll raster effect, RNG.

### Dynamic analysis (M5) — added after RetroArch was installed
* `tools/trace_analyser/libretro_host.py`: headless libretro frontend
  (ctypes) driving RetroArch's Genesis Plus GX core: deterministic power-on
  runs, scripted input, per-frame work RAM (byte-swap detected
  automatically), PNG capture, save states. `frame_trace.py` CLI on top.
* Confirmed in the emulator: cold-boot path values; RNG advances exactly
  once per serviced VBlank and never on lag frames; game-state sequence and
  screens (`$02` SEGA, `$06` intro story + title, `$0A` options, `$12`
  copyright, `$1C/$1E` demo setup, `$2A` opening scene, `$0E` in level),
  attract-mode cycle; `$FFDC00` is the player (type 1).
* Player physics: gravity (`$00BB2A`) and ground friction (`$00B53A`)
  modelled, verified by ROM execution (~900 inputs each) and against
  per-frame recordings; walk cap, jump take-off and variable jump measured.
  docs/player.md.
* Rust `coi-gameplay` crate: player physics, tested against the recorded
  frames.

### Input (M2) — 2026-12-06
* `ReadController` `$00AE4E` (VBlank, 3-button pad, port 1 only):
  `JoyHeld`/`JoyPressed` at `$FFF308/9`, layout confirmed in the emulator.
* `ReadPlayerInput` `$00CE3C`: direction swap (`InputSwapFlags`, toggled by
  object type 8) and A/B/C → shot / jump-attack per `ControlConfig`;
  Python model verified by ROM execution (~6,000 inputs), including an
  original bug (pressed Up/Left not cleared when swapped). docs/input.md.
* Options screen variables: `Difficulty` (Normal/Hard/Practice),
  `SoundTestIndex`, `ControlConfig`, cursor; confirmed in the emulator.
* Rust `coi-gameplay::player_input`, tested on a vector file that is itself
  checked against the ROM.
* Tools: `frame_trace.py --shot-delay`, `montage.py` (tile screenshots).

### Assets (M4) — 2026-12-06
* Compression: Nemesis (`$07FBAE`/`$07FBC0`) and Enigma (`$07FCEE`)
  decoders reimplemented and verified against the ROM routines on all
  229 inventoried blocks; sparse palette format (`LoadPalette` `$00CF3E`)
  verified on 32 lists. docs/assets.md.
* `tools/assets/inventory.py`: every block with evidence (call site,
  table, or validated pointer scan). 155 Nemesis + 74 Enigma + 32
  palettes, no overlaps; ~72% of the ROM now classified.
* `tools/assets/extract.py` (`make extract`): deterministic tile sheets,
  tilemaps, palettes and manifest into git-ignored `extracted/`.
* `CurrentLevel`/`CurrentRound` (`$FFFF44/46`) and the three attract demos
  (toy level, clock tower, forest) identified in the emulator.
* The jump-table blind spot at `$07FC38` (`jmp (a3)`) resolved: the four
  Nemesis row writers are now traced code.

### Sound / Z80 (M2, M5) — 2026-12-06
* Z80 decoder (`tools/disassembler/z80.py`), verified by assembling every
  opcode with GNU z80asm (unpacked locally like binutils).
* `tools/disassembler/z80_driver.py` (run by `make disasm`): RAM image as
  `LoadZ80Driver` leaves it, trace, listing. **Matching Z80 build**: each
  block reassembles to the ROM bytes.
* Driver structure: YM2612 timer-driven (timer A music with tempo divider,
  timer B effects/commands), command ranges and tables, sound bank at ROM
  `$070000` (music table `$07008D`), effect tables in Z80 RAM `$0F00`.
  `PlaySound` `$079F86` (97 call sites). docs/sound.md.
* **Data formats decoded** (2026-12-06): bank header, song and effect
  headers, sequence bytes (durations, notes, 32 commands with parameter
  counts), 25-byte FM voices; music voices come from a second bank
  (`$078000`) selected by the mailbox defaults `$1C0D`/`$1C0E`. Handlers
  named in `analysis/z80_symbols.toml`. `tools/assets/sound.py` parses
  all 27 songs and 40 effects: 33,752 of the bank's 33,968 bytes and all
  but 7 bytes of the Z80 RAM data blocks. The rest is unread header words,
  fill and three unreferenced sequences, which parse exactly to their gap
  ends. Every jump target lands on an element boundary, except one. Song
  `$90`'s control track jumps into song `$81`'s header. This is an
  original bug, confirmed in the emulator: Z80 RAM read from save states.
  The second time through, the song keeps one speed instead of its speed
  changes (docs/sound.md).
  `tests/regression/test_sound_data.py`.
* Sequence format **confirmed at run time**: every song and effect played
  in the emulator, and each frame the tracks' read pointers in Z80 RAM
  were all element starts of the parser, except the song `$90` stray jump
  (`tools/trace_analyser/sound_runtime_check.py`).
* Game events → sound ids (docs/sound.md): `StageMusic` `$0096B0`,
  `SoundTestIds` `$009F1E`, music-zone object `$94`, the pause mailbox
  writes (`sub_009770`) and all 115 constant `SoundId` sites. Every song
  is requested. Effects `$A4` (same data as `$A5`), `$AF`, `$BA` and
  `$C6` never are.
  Meanings of `$81`, `$8A` (try lost), `$A8` and the player sounds were
  observed at run time (`SoundId` logged with game and player state).

### Levels and collision (M3) — 2026-12-06
* 6 levels with 6/4/4/10/4/1 rounds (three tables agree); round header
  layout (`RoundHeaders` `$00E8F2`); block maps (16×16-pixel blocks,
  Nemesis-compressed; forest 0/0 = `$022D0E`, 240×16); collision types per
  block via `$FF1400` from Enigma `$00EF28`. Confirmed against RAM in the
  emulator (integration test). docs/levels.md.

### Stages and round rendering (M3/M4) — 2026-12-06
* `Stage` (`$FFFF42`, 28 stages) → level/round tables (`$00A008/$00A024`),
  stage art and palette; demo stages 2/6/25 confirmed. Full stage-loading
  sequence (`LevelStart` `$0095D2`) and the two indexed art loaders.
* `tools/assets/render_round.py`: renders any round's planes from the ROM
  alone. Forest 0/0 plane A is pixel-identical to the emulator (animated
  tiles aside) with an exactly matching palette (integration test); the
  three demo rounds differ only by animated tiles and setup-code patches,
  plus an unexplained clock-tower palette difference. (Superseded below:
  setup now executed, all four rounds exact; the palette "difference"
  was the fade-in.)
* Host: `calibrate_vram()`/`vram()` read VRAM out of the save state.

### Collision types and health (M3) — 2026-12-06
* All 18 collision types through the four probe tables (floor, ceiling,
  two walls; three newly traced): solid, jump-through platform, half
  block, slide slopes, pit, sinking, water, head-height death, damaging
  floor. Confirmed in real games by teleporting the player onto each type
  (integration test). Swimming movement explained.
* `PlayerPower`/`PlayerTries`/`InvincibilityTimer`, `DamagePlayer`,
  `LoseLifeNow`. docs/levels.md.

### Object placement (M3/M4) — 2026-12-06
* Start objects and streaming spawn lists per round (Nemesis or raw,
  128-pixel cell grid, difficulty-filtered records) fully decoded;
  `tools/assets/spawns.py` for all 29 rounds. Confirmed in the emulator,
  including an original data bug (an extra off-map object on Hard in the
  first round). docs/objects.md.

### Player movement (M3) — 2026-12-06
* Walk, turn, crouch, air steering, jump take-off and variable jump decoded
  ($00C8E8, $00C718, $00C834, $00C8A8). Python model checked against the
  ROM routines on Unicorn (9,000 cases) and a 97-frame emulator recording;
  ported to Rust (`Movement`).
* Explained: the jump speed (-$32000 before gravity, not -$2F580), the
  `$FFF406` bit 3 slower fall (jump held 38 frames), and the vx quirks
  (animation-change frames skip friction).
* routine_runner: `stub()` to skip routines such as PlaySound.

### Exact round rendering (M4) — 2026-12-06
* render_round.py now executes each round's setup routine (plus the round
  header load, one animation tick and the DMA flush) on Unicorn with a
  minimal VDP added to routine_runner.py. Forest 0-0 and the demo rounds
  0-2, 1-1 and 4-2 are pixel-identical to the game, both planes, except
  run-time animation (integration test).
* Decoded: animation slots ($00F472/$00F0C0: tile slots and map slots,
  on-screen gating), palette cycling ($00DAD2, $00DAFE), DMA queue.
* The clock-tower palette mismatch was a fade-in artefact; withdrawn.

### Sprites (M4) — 2026-12-06
* Mapping/animation format decoded from `BuildObjectSprites` ($001AB6);
  verified by predicting every sprite piece of every on-screen object for
  300 frames and finding each in the game's sprite table (integration
  test). Per-round enemy graphics table ($0589FC: tile base, points).
* `tools/assets/sprites.py`: draws a round's enemies from the ROM alone;
  ~20 more object types identified that way. docs/sprites.md.

### Object types (M3/M6) — 2026-12-06
* All 213 real object types listed in docs/objects.md with handler, name,
  where they appear, creator and confidence (3 confirmed, 180 strong, 24
  tentative, 6 unknown). Invisible scene objects are palette-fade and
  line-scroll controllers (helpers `$058D64`, `$058D9A`, `$05906E`).
* Scene scripts decoded (`SceneScripts` $068620, interpreter $00A276):
  they create the intro, opening, witch-defeated and ending objects.
* Emulator census of every stage, the attract sequence, the ending, game
  over and between-level screens (`object_census.py`), with contact sheets
  (`object_sheet.py`). 197 types were seen; the other 16 have no creator
  (unused, strong). Practice ends after 2-3 with its own scene (`$86`).
* New jump table `$00CCF6` (thrown item vs collision type; was data):
  collision type 8 is a block the thrown item breaks (creates `$05`).

### Disassembly coverage — 2026-12-06
* Resolved the last 6 unresolved indirect sites (new `byte_rel` table
  format; `DispatchByState` helper); the report now classifies every
  indirect site. 19,950 instructions, 0 analysis problems.
* Emulator test: the first level's six tile sets are in VRAM at the
  addresses `ArtLists` gives, byte-identical to our Nemesis output.

### Relocatable source (shift test) — 2026-12-06
* The source now rebuilds a working game with code and data moved:
  `tools/build/shift_test.py` inserts padding, rebuilds, and compares
  video **and sound** of every frame with the original in the emulator.
  Passing: attract + new game for 30,000 frames and every stage 0-27
  (6,000 frames each), with padding at `$0004FA` and at `$079EE0`, plus
  stage 27 with padding at 15 further addresses. Method:
  docs/methodology.md.
* Stage 27 (final room) failure resolved (2026-12-06): the test harness
  wrote `InvincibilityTimer` every frame. While that timer is set, the
  Mickey-and-Minnie object `$EB` (`sub_010F9E`) jumps to state 3 and
  skips the setup that stores its animation pointer. It was then drawn
  through pointer 0, which read bytes from low ROM, including code at
  `$0080AC`, so the picture depended on code layout. This was not a
  disassembly fault and not the game's own behaviour. The harness no
  longer sets invincibility in level 5 (`shift_test.drive`). Found by
  comparing RAM between the original and the padded build: every
  difference before frame 851 was a pointer moved by the padding.
* Found and declared as symbolic data: vectors; player art, indexed art,
  map blits, intro art, round headers (word pointers per level), player
  start positions, spawn lists, scene scripts, animation-slot records and
  frame lists, stage palette offsets, palette-cycle table, the per-round
  setup dispatch, bank-`$07` low-word tables; pointer immediates
  (palette-cycle table, scene-script compare, animation pointers); the
  Nemesis XOR row-writer distance; the RAM vector block's default
  animation pointer.
* The sound banks (`$070000`, `$078000`) are reached through the Z80 bank
  window and stay 32 KiB aligned (`.balign` filler); ROM size stays
  512 KiB (end filler as `.balign`), because size alone changes the sound.

### Byte coverage — 2026-12-06
* `tools/assets/coverage.py` assigns every ROM byte a class from the
  analysis and the asset parsers (metadata only):

  | Class | Bytes | Evidence |
  |---|---|---|
  | Nemesis / Enigma / palettes | 294,491 + 2,702 | decoded from referenced pointers |
  | code + jump tables | 81,260 + 2,864 | tracer |
  | player art | 40,192 | `PlayerArtTable` entries, 1 KiB copies |
  | sound sequences, tables, voices | 32,857 + 1,743 + 2,025 | `sound.py`: parsed from the song/effect tables with the driver's formats |
  | unreferenced sound (sequences that fit their gap; unread header words) | 77 + 55 | `sound.py` exact fit; rest of the bank window |
  | Z80 driver code image and mailbox | 3,846 | loader lengths (traced by `z80_driver.py`) |
  | sprite animations + mappings | 17,545 | `anim_extent.py` from `+$06` pointers |
  | declared data tables | 14,755 | `symbols.toml`, sizes from the readers' index ranges |
  | object placement | 10,046 | `spawns.py` (all rounds) |
  | plane/byte maps, block defs, map blocks, frame lists, copy sources | 7,684 | sizes from the code that reads them |
  | unreferenced but decoded (Nemesis, Enigma, mappings, art, maps) | 6,290 | decode fills the gap exactly; `?` = probable |
  | filler (`fill`, `fill?`, `pad?`) | 4,412 | `.balign`; `?` = runs of $00/$FF (heuristic) |
  | unreachable code (decodes, ends in rts/bra exactly at the gap end, or runs from after a jmp/rts into traced code) | 82 | `coverage.py` exact fit |
  | alignment pads (odd-address byte before data; zero word between Nemesis blocks) | 124 + 28 | `coverage.py` |
  | referenced, layout not read (`ref_data?`) | 0 | every referenced table is declared |
  | **unreferenced, unknown** | 32 | 9 gaps of 2-10 bytes (record tails after 28-entry stage tables, a 6-byte EnemyGfxTable record no count reaches, zero pairs between maps) |
* Findings with addresses: animation frame count (`$001ADA`, 0 = one
  static frame); round headers (`$2E` bytes); scene scripts; byte maps
  (`sub_00AE1E`); EnemyGfxTable structure (type, art, hit points, doubled
  on Hard); collision probe sets; hitboxes (256 x 4 bytes); text blocks
  (37 bytes per row); stage tables; boot init table; palette-cycle
  records; player starts; sine table; animation-slot frame lists and map
  blocks (tile `$0103B6-$01047C` exactly).
* Unused content (nothing references it): Nemesis block at `$049900`
  (150 tiles) with a probable plane map after it, Enigma map at `$02968A`,
  ~296 bytes of frame mappings, art between player frames 64 and 65, path
  lists at `$00B5DE`, and three routines: `UnusedStageSelectStep`
  (`$009F6E`, A/B step Stage 0-27 and print it), `$005BDE`,
  `UnusedPaletteFadeEntry` (`$07C358`).

### Milestone 2/6 starts
* Object system structure (slots, type dispatch, state dispatch, fields):
  docs/objects.md.
* Native workspace: `coi-engine` (fixed point, RNG, timestep, input,
  replay) and `coi-modding` (manifests, resolution, overlay, profile),
  plus an example mod.

## Current state of the 68000 disassembly

| Measure | Value |
|---|---|
| Rebuild | **byte-identical** (SHA-256 matches) |
| Instructions traced | 20,121, all emitted symbolically (0 raw) |
| Code bytes | 81,260 (15.5% of ROM) |
| Jump-table bytes | 7,798 |
| Data not yet decoded | 0 referenced + 32 unreferenced bytes (`coverage.py`) |
| Relocatable | shift test passes (video + sound), see above |
| Indirect jump/call sites | all resolved by a table or explained |
| Analysis problems | 0 |
| Named symbols | see `analysis/symbols.toml` (~80) |

Levels of understanding (docs/methodology.md): almost all traced code is
**disassembled** only. **Understood**: boot, main loop, frame sync,
VBlank/HBlank, RNG, object dispatch helpers, Z80 load, player gravity and
friction. **Verified by execution**: RNG, fill routines,
`CopyLongsToPort32`, `ApplyGravity`, `ApplyGroundFriction`. **Confirmed in
the emulator**: frame sync/RNG cadence, cold boot, player slot, physics.

## Verified findings (with evidence)

| Finding | Evidence |
|---|---|
| ROM identity, header checksum $4270 | `tests/regression/test_rom_identity.py` |
| Vectors (all → $200 except HBlank $D4C6, VBlank $CF92) | same |
| Decoder correct on every traced instruction | capstone agreement test; gas round-trip test |
| Rebuild matches | `tests/regression/test_matching_build.py` |
| RNG algorithm | ROM routine executed vs model, >1000 seeds per test run |
| `$9486/$94A6/$94B6` fill 32/16/8 longs; `$954C` copies 32 longs | executed |
| RNG steps once per serviced VBlank, never on lag frames | emulator, 3,600 frames; integration test |
| `$FFDC00` is the player; +$10/+$14/+$18/+$1C are x/y/vx/vy | emulator with scripted input |
| Gravity `$2A80`/`$2800`/`$1540`, cap `$60000`; friction `$1000`, cap `$16000` | ROM execution + recorded frames |
| Pad layout `$FFF308/9`; player input mapping `$00CE3C` | emulator per button; ROM execution vs model |
| Options: difficulty/sound test/control variables and values | emulator, options screen |
| Game states `$06 $08 $0A $12 $1C $1E $0C $0E` and attract cycle | emulator screenshots; integration test |
| Nemesis/Enigma/palette decoders | ROM routine vs model on every inventoried block |
| `$FFFF44` level, `$FFFF46` round | emulator, three demos + new game |
| Z80 decoder; Z80 driver listing reassembles to ROM bytes | z80asm round trip; tests/regression/test_z80_driver.py |
| Forest map = Nemesis `$022D0E` at `$FF2000`; collision table from `$00EF28` | emulator RAM vs decoder output |
| Static round reconstruction (forest 0/0 plane A, palette) | renderer vs emulator RAM/VRAM/palette; integration test |
| Demo stages 2, 6, 25 = rounds 0/2, 1/1, 4/2 | `DemoStages` vs emulator `CurrentLevel/Round` |
| Collision types 1, 2, 5, 6, 9, 13, 14; POWER/TRIES/invincibility | teleport experiments in real games; integration test |
| Object placement format; forest 0/0 start-list off-by-one on Hard | emulator RAM and spawned objects vs parser; integration test |
| Sprite mapping/animation format | predicted pieces vs SpriteTableBuffer, 300 frames; integration test |
| Player walk/air/jump rules | ROM execution (9,000 cases) + 97-frame recording; integration test |
| Round rendering, animation slots, palette cycling | both planes of 4 rounds vs the game's RAM/VRAM/palette; integration test |

## Unverified / inferred (needs dynamic evidence)

* Game state `$10` relies on a3–a5 staying unchanged while H-int is on.
* `$FFFF04` is a top score.
* GameStateTable entries not yet reached: `$10`, `$14`–`$1A`, `$24`,
  `$26`, `$2C`, `$2E`. What exactly `$1C`/`$1E` set up.
* `$FFF40A` (disables button mapping) and where object type 8 is placed.
* Where the jump take-off speed −`$2F580` and walk acceleration come from;
  the vx quirk (`$7000`→`$9000`).
* What sets `$FFF406` bit 3 (lower falling gravity).
* Whether lag frames ever occur in normal play.

## Known issues / open problems

* The sound banks' contents (`$070000-$0784AF`) are addressed by the Z80
  through raw window addresses: padding *inside* them breaks the music.
  The second bank (`$078000`, music voices) is selected by the mailbox
  defaults `$1C0D`/`$1C0E` (docs/sound.md).
* Relocation (`tools/build/shift_test.py`, padding inserted, video and
  sound compared frame by frame), all identical:
  * attract + new game, padding at 2 + 22 addresses across the ROM;
  * every forced stage 0-27: Normal (2 addresses), Hard and Practice;
  * game over (`--gameover`, states `$18/$1A`, then boot and title);
  * Hard and Practice new games (`--difficulty`; starting POWER observed
    3 Normal, 2 Hard, 5 Practice);
  * level complete (`--clear`: `LevelCompleteFlag` forced, LEVEL n
    COMPLETED scene, bonus tally, next level load) from every stage in
    Normal and from every stage Practice can reach (0-12);
  * final boss and the whole ending (`--ending`: boss fought by the
    census method, witch-defeated scene `$2C/$2E`, ending `$14/$16` of
    ~12,100 frames, back to boot), 27,000 frames at 2 addresses;
  * one whole game (`--chain`: attract new game, the level-complete flag
    set after 600 frames in each stage so the game loads stages 1-27
    itself, then the boss and the ending, back to boot), 98,000 frames
    at 2 addresses. On the way stage 2 restarts a few times (pits) and
    stage 15 leads straight to stage 22 without the level-complete
    scene: the player walked through a doorway (`RoundExitFlag`, object
    `$07`), and `NextStage[15]` is 22.

  * one whole game leaving rounds through their own exit doorways
    (`--doors`: the player teleported onto each exit door placement in
    turn; the flag where no door did it: the boss rounds and stages 5
    and 23), 70,000 frames at 2 addresses.
    Route taken: 0, 2, 3, 1, 4 | 5-8 | 9-12 | 13, 21, 22 | 23-26 | 27,
    every step as `NextStage` gives.

  Not exercised: the other branches of level 3 by doorway (stages 14-20
  are covered by `--chain` and forced stages), and Practice chosen on the options screen (set in RAM).
  Observed on the way: Practice goes from level 0 to stage 7, from
  level 1 to stage 9, and ends after level 2. Forcing Practice into
  stages 13-27, which it never reaches, crashes the emulator core
  (segfault, both builds); not a ROM finding.
* Pointers: every referenced table is declared and no undecoded byte
  holds a pointer-like value (`coverage.py`). In code
  (`test_no_unnamed_rom_addresses_in_code`) every absolute operand into
  the ROM is labelled; of the ~380 long immediates in the ROM range, the
  three used with an address register are two labels and a RAM offset,
  and the rest are speeds, scores, VDP words and packed art/map index
  bytes (those equal to code addresses were read one by one).

* All 18 indirect jump/call sites are resolved by a table or explained
  (`indirect_flow` in `build/disasm_report.json`; `make disasm` prints any
  unresolved one). Code only reachable through pointers stored in data
  (not via a jump table) may still be untraced.
* 32 bytes of the ROM (0.006%) are not explained (`tools/assets/coverage.py`):
  9 gaps of 2-10 bytes, none referenced. Every referenced table is now
  declared. About 42 inline tables were declared from their readers (record layout and count; counts taken from the extent are
  marked tentative). ArtLists per-round entries, the EnigmaDec bit masks
  (`$07FE3C`) and an unreferenced palette (`$06920E`) were declared;
  78 bytes of unreachable code fragments are identified by exact fit.
  No undecoded byte hides a raw ROM pointer: `coverage.py` lists every
  long in undecoded bytes whose value is a known code/label address. The
  one left is two words of a record table ($06DC1E) and are pinned by `tests/regression/test_coverage.py`.
  Sound data is parsed with the driver's formats (`sound.py`), and the
  sequence structure is confirmed against the running driver. What each
  command does is read from the handlers; no audio comparison yet. `fill?` (3,859 bytes of $00/$FF runs) is a
  heuristic.
* Object type ids `$5C`, `$5E`, `$63` point at non-code (presumed unused).
* Header region field is "US" ("S" is non-standard); serial prefix "Gk".
* Emulator traces are per-frame only (libretro has no CPU trace API).
* SDL3 dev packages are not installed system-wide; SDL3 is built
  locally into build/sdl3 (tools/build/setup_sdl3.sh) for the window.
* Z80: ~52% of loaded bytes are data (effect tables and sequences, song
  `$92`), now parsed by `sound.py`. `$E2` is used by no sequence;
  `$FC` (pause control) is confirmed by observing a pause. Z80 RAM can be read
  at offset `$10010` of a libretro save state (docs/sound.md).

## Test results (2026-12-06)

* `make test`: **88 passed** (Python: unit, ROM identity, matching build,
  capstone cross-check, routine execution, emulator integration).
* `make native-test`: **35 passed** (engine 15, gameplay 5, modding 14,
  example-mod integration 1).
* `make disasm`: IDENTICAL, 0 raw instructions, 0 analysis problems.
* `pytest tests/integration`: **17 passed** (includes 3 shift tests and the song `$90` stray jump).
* Shift sweep (`shift_test.py`, video + sound): all runs identical (58 + 15 stage 27 runs at further addresses); full sweep re-run 2026-12-06 evening after the late table declarations: 58/58. Padding at 22 further addresses spread over the whole ROM (code, tables, Nemesis/Enigma art, palettes, the Nemesis decoder; the sound banks excluded) with the attract + new-game scenario (12,000 frames): 22/22 identical.

## Remaining tasks (next, in order)

1. Assets, next layer: replay setup-code patches and animated tiles in
   the round renderer; uncompressed player art (`$016B80`); collision
   type meanings.
2. Unexamined functions: read the largest (`function_levels.py --list
   unexamined`) and the per-level `$FF98xx` effect work area.
3. Sound: compare the YM2612/PSG model sample by sample with an
   accurate reference and measure the FM/PSG mix (the native driver
   runs, ROADMAP M7); a converter to an intermediate format for mods.
4. Rest of the player: walk acceleration routine, jump start, swimming,
   enemy contact (`$0092D2`).
5. Use the instruction traces on the unexamined executed functions
   (746; `function_levels.py --list unexamined`).

## Relevant commits

See `git log`. Milestone commits are prefixed `M0`, `M1`, ...

