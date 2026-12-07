# Bosses — confirmed (health and how hits count), partial (attack patterns)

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

## The 2-3 statue cycle — partial

The statue's handler has no hit check (no `CheckBounced` or
`CheckThrownItemHit` call in `ObjDB_Boss`). The statue
(`$DB`, `+$2A` = 4) waits in state 3 until a falling statue piece
(`$DC`) lands: the piece sets the statue's `+$29` (`$01172E`). The statue
then pushes the pieces at that height away (piece state 4: 4 px/frame,
sound `$B5`) and takes 1 from `+$2A` 20 frames later (`$01146C`).
With the player idle the statue never leaves state 3 (12,000
frames). In the emulator fight, each of the five cycles came 36–136 frames
after a bounce on a frog (`$DD`). The code steps between the frog and a
piece starting to fall have not been traced.

The frogs keep a hop counter in `+$26` (2–5 at random, `$011862`). When it
runs out, a frog spawns three minions (`$CE`) at speeds 8, 4 and 2
px/frame toward the player's side (`$0119B4`). On Hard the counter
restarts at 1–4 (`$011A3A`). A bounce or item on a frog makes every
minion jump (state 4, `$011AA2`).

## Not yet done

* Attack patterns and phases (the state tables are listed in
  `docs/objects.md`; timings not measured).
* What makes a 2-3 statue piece fall (above).
