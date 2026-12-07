# Bosses — confirmed (health, how hits count, end), observed (patterns)

Each boss keeps its health, or a hit count, in one byte of its slot.
`tools/trace_analyser/boss_fight.py` fights every boss in the emulator and
records that byte. The player is kept alive and dropped onto the bosses
(the loop is described in the tool). All six bosses were beaten this way,
on Normal and on Hard (`--hard`). `test_boss_health_forest` repeats the forest fight.

| Stage | Round | Object (slot) | Health byte | Start | One hit | Beaten | Emulator (Normal; Hard) |
|---|---|---|---|---|---|---|---|
| 4 | 0-5 forest | `$D9` tree face | `+$2A`, counts down | 10, Hard 20 (`$011DC4`) | bounce −2, thrown item −1 (`$011FC0`/`$011FC4`) | ≤ 0: state `$0B` for `$B4` frames; every `$64` object gets `+$28` = 1 (`$011FEA`) | 10, 8, 6, 4, 2, 0 (5 bounces); Hard 20 … 0 (10) |
| 8 | 1-3 | `$D4` (with `$D2` spring legs) | `+$2A`, down | 10, Hard 20 (`$01280A`) | bounce −2, item −1 (`$012A9A`/`$012A9E`, `sub.b` at `$012AC0`) | ≤ 0: state `$0A` | 10 … 0; Hard 20 … 0 |
| 12 | 2-3 | `$DB` stone statue | `+$2A`, down | 4 (`$011376`), no Hard change | −1 per cycle (`$011482`), see below | 0: state 6 | 4, 3, 2, 1, 0; Hard the same |
| 22 | 3-9 | `$CB` | `+$27`, counts **up** | 0 | bounce +2, item +1 (`$013786`/`$01378A`) | ≥ 12 (`$013432`): sound `$99` | 0, 2 … 12 (6 bounces); Hard the same |
| 26 | 4-3 | `$C8` body; hits land on the head `$C9` | body `+$2A`, up | 0 | head bounce sets body `+$27` bits 2 and 1, item bit 1 (`$014280`/`$014288`); body state 7 (`Boss43_HitState`, `$013DB2`) adds 2 or 1 | ≥ 16 (`$013DD6`): four sparkles `$62`, body removed | 0, 2 … 14, then removed (8 bounces); Hard the same |
| 27 | 5-0 | `$E1` final boss | `+$29`, down | 5, Hard 10 (`$010564`) | bounce −1 only; it has no thrown-item check (`$01073E`, `$010774`) | 0: `$FFF45A` = 1, state `$0D`; the player then walks to the centre on his own (state `$2F`/`$30`) | 5 … 0; Hard 10 … 0 |

A hit plays sound `$BE`; all but the final boss also accept thrown items.
After a hit the boss enters a hit state for a set time: `$3C` frames for
`$D9`, `$40` for `$D4`, `$78` for `$E1`. Whether that state blocks
further hits was not checked.
In the emulator, rounds 0-5 to 3-9 and 4-3 left gameplay for game state
`$24` after the boss. In 2-3 and 4-3 that came right after the player
reached the gem (`$4D`) left behind, with the star ring `$95` in 2-3.
For the other rounds the fight loop's teleports may have collected it
without being logged.

## The 4-3 head

The head (`$C9`) runs its hit check only in its own state 4
(`sub_014248`), and only while the shared phase byte `+$26` is not 1 or
2. Its stomp box (`HitBoxes` 187) spans y −16 to −8 from the head, 8 px
tall. The body picks its next move from where the player is
(`$01395E`). In the emulator, a player standing inside the body after a
bounce held it switching between two states every frame. That is a side
effect of teleporting, but a real player could probably cause the same
thing.

## The 2-3 statue: knocked down with frogs — confirmed

The statue's handler has no hit check (no `CheckBounced` or
`CheckThrownItemHit` call in `ObjDB_Boss`): it is damaged by kicking its
frogs into it. The statue is a stack of pieces (`$DC`).

1. A frog (`$DD`) bounced on or hit by an item flips over (sound `$A8`,
   state 2, `$0118B2`) and falls to the ground (state 3). There its
   horizontal speed doubles (`$0118F6`).
2. Moving right it is in state 4. Moving left (state 5) it slides until
   it is `$120` px left of the statue, then reverses into state 4
   (`$011944`).
3. In state 4 the frog slides right until it is within `$20` px of the
   statue (`BossX`, `$01191C`). It then sets the statue's `+$29`, stores
   its own y in the statue's `+$32`, and is defeated (`DefeatEnemy`,
   points).
4. The statue, waiting in state 3 (`$01141C`), sends every piece whose y
   equals that stored y into state 4. That piece is pushed out at
   4 px/frame (sound `$B5`). 20 frames later the statue takes 1 from
   `+$2A` (`$01146C`).

A statue piece landing (`$01172E`) also sets `+$29`. With the player
idle the statue stays in state 3 (12,000 frames). In the emulator fight,
each of the five cycles came 36–136 frames after a bounce on a frog. That
matches the slide time. A frame-by-frame log of the frogs confirms the
chain: frog `$D580` bounced at frame 714 (state 7 → 2 → 3 → 5), turned
at x = 17 (state 4, vx +4) and reached the statue (x 304) at frame 829.
The statue's `+$29` was set that frame and `+$2A` went 4 → 3 at 850.

The frogs keep a hop counter in `+$26` (2–5 at random, `$011862`). When it
runs out, a frog spawns three minions (`$CE`) at speeds 8, 4 and 2
px/frame toward the player's side (`$0119B4`). On Hard the counter
restarts at 1–4 (`$011A3A`). A bounce or item on a frog in state 7 also makes every
minion jump (state 4, `$011AA2`) before the frog flips over as above.

## Patterns — observed (emulator), not yet tied to the code state by state

`tools/trace_analyser/boss_pattern.py` runs each boss round for 3,000
frames with the player standing at the start, kept alive, with no input.
It logs the boss slot's state changes and every object created. Bosses
that react to the player's position were seen from that one position
only. Durations are in frames.

* **0-5 `$D9` tree face.** After a short intro it repeats a cycle of
  about 424 frames: states 3 (20), 4 (20), 5 (62), 6 (71, moves left to
  x ≈ 176), 7 (111, back at x ≈ 383), 8 (20), 9 (120). At the start of
  state 7, five acorns (`$DA`) fall from the top of the screen at
  different x. They burst on the ground (`$03`) about 104 frames later.
* **1-3 `$D2` spring legs with `$D3`/`$D4`.** The intro takes 453 frames
  (states 1–3). The boss then hops: state 4 (81), 5 (6), 6 (6), moving
  between x 258 and 271. After two or three hops it enters 7 (66), 8 (4),
  9 (284). Boxing gloves (`$D5`) appear at the screen sides (x 160 and
  544, y 188) and throw a stream of rings (`$D6`), one every 4 frames,
  15 per glove. Sixteen spring-stack objects (`$D7`) were created during
  the run.
* **2-3 `$DB` statue.** With nobody kicking frogs the statue stays in
  state 3 (see above). A frog (`$DD`) appears at frame 328. Every 332
  frames it spawns three minions (`$CE`), 48 px further left each time
  as it hops toward the player.
* **3-9 `$CB`.** The cycle is about 700 frames and moves between x ≈ 3,505
  and 3,780: states 1 (64), 2 (54, rises), 4–6 (25), 7 (78–120),
  8 (1), 9 (32–96), then sometimes 11 (51) and 12 (40) before 7 again.
  Striped shots (`$CD`) come in bursts of 16, one every 7–8 frames
  (130 in 3,000 frames).
* **4-3 `$CA`/`$C9`/`$C8`.** The upper part alternates between states 1
  and 3 on a 129-frame cycle (101–154). The whole boss walks toward the
  player (x 320 → 48, where the player stands) and stays there. Nothing
  is spawned; its danger is contact. The head can be hit only in its
  state 4 (above).
* **5-0 `$E1` witch.** Intro: states 1 (161), 2 (30), 3 (60), 4 (30).
  Then a cycle of about 604 frames: 5 (80), 6 (96), 7 (24), 8 (140),
  10 (120), 11 (120), 12 (24). In state 12 she moves to another of
  three places: (352, 272), (240, 336), (464, 336). As state 5 starts,
  four green skull ghosts of each type (`$E3`, `$E6`, `$E7`) appear at
  four points around her, and the palette flashes (`$ED`). The flash
  comes again at state 8.

## Not yet done

* The meaning of each boss state in the code (the timings above are
  observed, not read from the state routines).
* Patterns while the player moves or attacks (the bosses that aim at
  the player were only seen with him standing at the start).
