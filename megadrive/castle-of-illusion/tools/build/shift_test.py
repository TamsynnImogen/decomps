#!/usr/bin/env python3
"""Shift test: is the disassembly relocatable?

Builds the source with padding inserted before a ROM address, fixes the
header's ROM-end field and checksum (the boot code verifies them at
$00032A), then runs the original ROM and the shifted one in the emulator
with the same input and compares every video frame and the sound output
of every frame.

If any address is still hard-coded (a pointer stored as a plain number),
the shifted game reads the wrong bytes and its picture diverges or it
crashes. Identical video over the scenario means the code and data the
scenario exercises are relocatable.

    shift_test.py [--at 0x0004FA] [--pad 0x100] [--frames 12000]

Outputs (git-ignored): build/shift/*.bin, build/shift/*.json and PNGs of
the first differing frame.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler"),
                str(ROOT / "tools" / "build"), str(ROOT / "tools" / "trace_analyser")]

OUT = ROOT / "build" / "shift"
HDR_ROM_END, HDR_CHECKSUM = 0x1A4, 0x18E


def fix_header(data: bytearray) -> None:
    """ROM end and checksum as the boot code checks them: word sum of
    $200..end."""
    data[HDR_ROM_END:HDR_ROM_END + 4] = (len(data) - 1).to_bytes(4, "big")
    s = sum(int.from_bytes(data[i:i + 2], "big") for i in range(0x200, len(data) - 1, 2))
    data[HDR_CHECKSUM:HDR_CHECKSUM + 2] = (s & 0xFFFF).to_bytes(2, "big")


def build_shifted(at: int, pad: int) -> Path:
    from common.rom import load_rom
    import analyse
    from emit_gas import Emitter
    from build import assemble, link_flat, binutils
    rom = load_rom()
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    inside = any(i.addr < at < i.end for i in [a.instructions.get(a.owner.get(at))] if i) or \
        any(t.addr < at < t.end for t in list(a.tables.values()) + list(a.data_tables.values()))
    if at & 1 or inside:
        raise SystemExit(f"${at:06X} is inside an instruction or table, or odd")
    OUT.mkdir(parents=True, exist_ok=True)
    src = OUT / f"shift_{at:06X}_{pad:X}.s"
    src.write_text(Emitter(a, pad_at=at, pad=pad).emit())
    obj, elf, out = src.with_suffix(".o"), src.with_suffix(".elf"), src.with_suffix(".bin")
    for r in (assemble(src, obj), link_flat(obj, elf, out)):
        if r.returncode:
            raise SystemExit(r.stderr[-3000:])
    data = bytearray(out.read_bytes())
    # .balign filler (fill_align) can absorb padding placed before it.
    if not len(rom.data) <= len(data) <= len(rom.data) + pad:
        raise SystemExit(f"size {len(data):#x}, expected {len(rom.data):#x}..{len(rom.data) + pad:#x}")
    linked = linked_symbols(elf, binutils)
    check_lo16(a, linked, data)
    check_sound_bank(linked, data)
    fix_header(data)
    out.write_bytes(bytes(data))
    return out


def linked_symbols(elf, binutils):
    r = subprocess.run([binutils("nm"), str(elf)], capture_output=True, text=True, check=True)
    linked = {}
    for line in r.stdout.splitlines():
        parts = line.split()
        if len(parts) == 3:
            linked[parts[2]] = int(parts[0], 16)
    return linked


def check_sound_bank(linked, data):
    """Z80MailboxInit's first two bytes select the Z80 bank (A23-A16, A15):
    they must still name SoundBank, which must be 32 KiB aligned."""
    bank = linked["SoundBank"]
    m = linked["Z80MailboxInit"]
    sel = data[m] << 16 | (data[m + 1] & 1) << 15
    if bank % 0x8000 or sel != bank:
        raise SystemExit(f"SoundBank at ${bank:06X} but Z80MailboxInit selects ${sel:06X}")


def check_lo16(a, linked, data):
    """lo16 table entries hold the low word of a label whose high word the
    code supplies; the linker only range-checks them loosely, so verify
    every entry against the label's linked address."""
    from emit_gas import Labeller
    names = Labeller(a).names
    for t in a.data_tables.values():
        if "lo16" not in t.fields:
            continue
        for i in range(t.count):
            p = t.addr + 2 * i
            old = (t.hi << 16) | int.from_bytes(a.rom[p:p + 2], "big")
            new = linked[names[old]]
            q = linked[names[t.addr]] + 2 * i
            got = int.from_bytes(data[q:q + 2], "big")
            if new >> 16 != t.hi or got != new & 0xFFFF:
                raise SystemExit(f"lo16 entry at ${p:06X}: {names[old]} now at ${new:06X}, "
                                 f"outside bank ${t.hi:02X}")


# Genesis Plus GX keeps 68000 RAM word-swapped on little-endian hosts
# (libretro_host.calibrate_ram_order); set directly so no frames are spent.
STAGE = None        # --stage: force this Stage ($FFFF42) for a new game
DIFFICULTY = None   # --difficulty: Difficulty ($FFFF0D) written at frame
                    # 9500 (after the options screen at ~9331 resets it,
                    # before the new game starts)
CLEAR = False       # --clear (with --stage): at frame 2500, once the stage
                    # is playing, set the level-complete flag ($FFF44F,
                    # read at $00981C -> GameState $24) and from then on
                    # only press START now and then, without RAM writes
ENDING = False      # --ending: stage 27, fight the final boss (the census
                    # method: teleport above a live object every 100
                    # frames, bounce), then hands off through the
                    # witch-defeated scene ($2C/$2E) and the ending ($14/$16)
CHAIN = False       # --chain: new game from the attract scenario, then in
                    # each stage, after 600 frames of play, the
                    # level-complete flag is set, so the game itself
                    # loads stages 1..27; at 27 the --ending fight
DOORS = False       # --doors: like --chain, but each round is left through
                    # its own exit doorways (object $07 placements with
                    # +$22 = 0, the player teleported onto each in turn);
                    # the level-complete flag only where no door works
GAMEOVER = False    # --gameover: POWER and TRIES set to 1 at frame 10600 of
                    # the attract scenario, so the next hit ends the game
                    # (game over $18, $1A, then boot and title again)


def drive(h, frame):
    """Input for frame `frame`, plus (with --stage) RAM writes that force the
    stage and keep the player alive. Writes depend only on RAM, never on ROM
    addresses, so both builds get identical treatment."""
    if (CHAIN or DOORS) and frame >= 10528:
        return chain(h, frame)
    if STAGE is None:
        if DIFFICULTY is not None and frame == 9500:
            h.ram_swapped = True
            h.write(0xFFFF0D, bytes([DIFFICULTY]))
        if GAMEOVER and frame == 10600:
            h.ram_swapped = True
            h.write(0xFFF322, (1).to_bytes(2, "big"))   # POWER
            h.write(0xFFF324, (1).to_bytes(2, "big"))   # TRIES
        return scenario(frame)
    h.ram_swapped = True
    if ENDING and frame >= 1200 and (getattr(h, "_fight", None) is not None or
                                     (h.u16(0xFFF300) == 0x0E and h.u16(0xFFFF42) == 27)):
        return fight(h, frame)
    if CLEAR and getattr(h, "_cleared", False):
        return {"START"} if (frame // 30) % 4 == 0 else set()
    if frame < 400 or 406 <= frame < 706:
        return set()
    if frame < 406 or frame < 712:
        return {"START"}
    playing = h.u16(0xFFF300) == 0x0E and h.u16(0xFFDC00) == 1 and h.u16(0xFFFF42) == STAGE
    if not playing and h.u16(0xFFF300) != 0x0E:
        h.write(0xFFFF42, STAGE.to_bytes(2, "big"))
    if not playing and DIFFICULTY is not None:
        h.write(0xFFFF0D, bytes([DIFFICULTY]))
    if not playing and frame < 6000:
        return {"START"} if (frame // 8) % 2 else set()
    h.write(0xFFF322, (3).to_bytes(2, "big"))      # POWER
    h.write(0xFFF324, (3).to_bytes(2, "big"))      # tries
    # Invincibility keeps the player alive, but not in level 5: the final
    # room's Mickey-and-Minnie object ($EB, sub_010F9E) jumps to state 3
    # while InvincibilityTimer is set, skips its state-0 setup and is
    # drawn with animation pointer 0 (sprite data read from address 0
    # onwards). That was the forced stage-27 "corruption".
    if h.u16(0xFFFF44) != 5:                       # CurrentLevel
        h.write(0xFFF446, bytes([0x5B]))
    if CLEAR and frame >= 2500:
        h.write(0xFFF44F, bytes([1]))
        h._cleared = True
        return set()
    i = frame
    keys = {"RIGHT"} if (i // 600) % 5 != 4 else {"LEFT"}
    if i % 90 < 20:
        keys.add("C")
    if i % 200 < 3:
        keys.add("A")
    return keys


def fight(h, frame):
    """--ending input from the first frame of play in stage 27."""
    if getattr(h, "_fight", None) is None:
        h._fight, h._k, h._hands = frame, 0, False
    i = frame - h._fight
    gs = h.u16(0xFFF300)
    if gs in (0x0C, 0x0E) and not h._hands:
        h.write(0xFFF322, (3).to_bytes(2, "big"))      # POWER
        h.write(0xFFF324, (3).to_bytes(2, "big"))      # tries
        h.write(0xFFF320, (9).to_bytes(2, "big"))      # throwable items
        if h.u16(0xFFDC02) & 0xFF >= 0x2C:             # player walks off by himself
            h._hands = True
    if gs not in (0x0C, 0x0E) or h._hands:
        return {"START"} if gs not in (0x0C, 0x0E) and i % 400 == 399 else set()
    if i % 100 == 0:
        slots = [0xFFD000 + 0x40 * n for n in range(48)] + [0xFFDC40 + 0x40 * n for n in range(15)]
        live = [s for s in slots if h.u16(s) and not (h.u16(s + 2) >> 8) & 4]
        if live:
            s = live[h._k % len(live)]
            h._k += 1
            x, y = h.u16(s + 0x10), h.u16(s + 0x14)
            x, y = x - 0x10000 if x & 0x8000 else x, y - 0x10000 if y & 0x8000 else y
            h.write(0xFFDC10, ((max(16, x) & 0xFFFF) << 16).to_bytes(4, "big"))
            h.write(0xFFDC14, ((max(16, y - 72) & 0xFFFF) << 16).to_bytes(4, "big"))
            h.write(0xFFDC18, bytes(8))
    j = i % 100
    return {"C"} if j < 2 else {"DOWN"} if j < 60 else {"A", "B"} if 80 <= j < 83 else set()


_EXITS = {}


def exit_doors(stage):
    """Exit doorway positions of a stage, from the original ROM's placements
    (the same data in both builds)."""
    if stage not in _EXITS:
        sys.path.insert(0, str(ROOT / "tools"))
        from common.rom import load_rom
        from assets.spawns import round_objects
        d = load_rom().data
        o = round_objects(d, d[0x00A008 + stage], d[0x00A024 + stage])
        recs = [r for g in o["spawn_list"]["groups"].values() for r in g["records"]] + \
            o["start_objects"]["records"]
        _EXITS[stage] = [(r["x"], r["y"]) for r in recs
                         if r["type"] == 7 and "normal" in r["difficulties"] and r["param"] < 11
                         and d[0x0006B0 + 2 * r["param"] + 1] >> 5 == 0]
    return _EXITS[stage]


def chain(h, frame):
    """--chain input once the attract new game is in its first round."""
    h.ram_swapped = True
    gs, stage = h.u16(0xFFF300), h.u16(0xFFFF42)
    if getattr(h, "_fight", None) is not None or (gs == 0x0E and stage == 27):
        return fight(h, frame)
    if gs != 0x0E:
        h._since = None
        return {"START"} if (frame // 30) % 8 == 0 and gs not in (0x0C, 0x20, 0x22) else set()
    if getattr(h, "_since", None) is None:
        h._since = frame
    h.write(0xFFF322, (3).to_bytes(2, "big"))          # POWER
    h.write(0xFFF324, (3).to_bytes(2, "big"))          # tries
    if h.u16(0xFFFF44) != 5:
        h.write(0xFFF446, bytes([0x5B]))               # invincibility
    t = frame - h._since
    doors = exit_doors(stage) if DOORS else []
    if doors and t >= 120 and (t - 120) % 300 == 0 and (t - 120) // 300 < len(doors):
        x, y = doors[(t - 120) // 300]
        h.write(0xFFDC10, ((max(16, x - 8) & 0xFFFF) << 16).to_bytes(4, "big"))
        h.write(0xFFDC14, ((max(16, y - 16) & 0xFFFF) << 16).to_bytes(4, "big"))
        h.write(0xFFDC18, bytes(8))
    if t == (120 + 300 * len(doors) if doors else 600):
        h.write(0xFFF44F, bytes([1]))                  # LevelCompleteFlag
    i = frame
    keys = {"RIGHT"} if (i // 600) % 5 != 4 else {"LEFT"}
    if i % 90 < 20:
        keys.add("C")
    return keys


def scenario(frame):
    """Buttons for frame i: attract (title + demos), then a new game played
    holding right with regular jumps and throws."""
    if frame < 9000:
        return set()
    i = frame - 9000
    if i < 1200:
        return {"START"} if i % 300 < 4 else set()
    keys = {"RIGHT"}
    if i % 90 < 20:
        keys.add("C")
    if i % 200 < 3:
        keys.add("A")
    return keys


def record(rom_path: str, frames: int, png_dir: str) -> None:
    """Child process: run the scenario, print one hash per frame."""
    from libretro_host import LibretroHost
    h = LibretroHost(rom_path, workdir=str(ROOT / "build" / "emu"))
    h.audio_capture = []
    hashes = []
    for i in range(frames):
        h.run(1, drive(h, i))
        fb = h.frame[0] if h.frame else b""
        # video and the sound generated this frame
        au = b"".join(h.audio_capture)
        h.audio_capture.clear()
        hashes.append(hashlib.blake2b(fb, digest_size=8).hexdigest()
                      + hashlib.blake2b(au, digest_size=4).hexdigest())
    print(json.dumps(hashes))


def first_png(rom_path, frame, path):
    from libretro_host import LibretroHost
    h = LibretroHost(rom_path, workdir=str(ROOT / "build" / "emu"))
    for i in range(frame + 1):
        h.run(1, drive(h, i))
    h.screenshot_png(path)


def stage_args():
    return ([] if STAGE is None else ["--stage", str(STAGE)]) + (["--gameover"] if GAMEOVER else []) + (["--clear"] if CLEAR else []) + (["--ending"] if ENDING else []) + (["--chain"] if CHAIN else []) + (["--doors"] if DOORS else []) \
        + ([] if DIFFICULTY is None else ["--difficulty", str(DIFFICULTY)])


def run_child(rom_path, frames):
    r = subprocess.run([sys.executable, __file__, "--record", str(rom_path), "--frames", str(frames)]
                       + stage_args(),
                       capture_output=True, text=True)
    lines = [l for l in r.stdout.splitlines() if l.startswith("[")]
    if not lines:
        raise SystemExit(r.stderr[-3000:])
    return json.loads(lines[-1])


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--at", type=lambda v: int(v, 0), default=0x0004FA)
    ap.add_argument("--pad", type=lambda v: int(v, 0), default=4)
    ap.add_argument("--frames", type=int, default=12000)
    ap.add_argument("--record")
    ap.add_argument("--png")
    ap.add_argument("--stage", type=int, help="force a stage (0-27) instead of the attract scenario")
    ap.add_argument("--gameover", action="store_true", help="attract scenario ending in a game over")
    ap.add_argument("--difficulty", type=int, choices=(0, 1, 2), help="Difficulty for the attract new game (1 Hard, 2 Practice)")
    ap.add_argument("--clear", action="store_true", help="with --stage: force the level-complete scene")
    ap.add_argument("--ending", action="store_true", help="stage 27: beat the final boss and run the ending")
    ap.add_argument("--chain", action="store_true", help="new game, every stage cleared in turn, then the ending")
    ap.add_argument("--doors", action="store_true", help="like --chain, leaving rounds through their exit doors")
    args = ap.parse_args(argv)
    global STAGE, GAMEOVER, DIFFICULTY, CLEAR, ENDING, CHAIN, DOORS
    DIFFICULTY = args.difficulty
    CLEAR = args.clear
    ENDING = args.ending
    CHAIN = args.chain
    DOORS = args.doors
    STAGE = 27 if ENDING else args.stage
    GAMEOVER = args.gameover
    if args.record:
        if args.png:
            first_png(args.record, args.frames, args.png)
        else:
            record(args.record, args.frames, "")
        return 0
    from common.rom import load_rom
    shifted = build_shifted(args.at, args.pad)
    ref = run_child(load_rom().path, args.frames)
    got = run_child(shifted, args.frames)
    diff = next((i for i, (x, y) in enumerate(zip(ref, got)) if x != y), None)
    what = None
    if diff is not None:
        what = "+".join(n for n, a, b in (("video", ref[diff][:16], got[diff][:16]),
                                          ("audio", ref[diff][16:], got[diff][16:])) if a != b)
    res = {"at": f"${args.at:06X}", "pad": args.pad, "frames": args.frames, "stage": STAGE,
           "first_difference": diff, "differs_in": what, "rom": str(shifted.relative_to(ROOT))}
    if diff is not None:
        for name, p in (("ref", load_rom().path), ("shift", shifted)):
            png = OUT / f"diff_{args.at:06X}{'' if STAGE is None else f'_s{STAGE}'}_{name}.png"
            subprocess.run([sys.executable, __file__, "--record", str(p), "--frames", str(diff),
                            "--png", str(png)] + stage_args(), capture_output=True)
            res[name + "_png"] = str(png.relative_to(ROOT))
    (OUT / f"result_{args.at:06X}_{args.pad:X}{'' if STAGE is None else f'_s{STAGE}'}.json").write_text(json.dumps(res, indent=1))
    print(json.dumps(res, indent=1))
    return 0 if diff is None else 1


if __name__ == "__main__":
    sys.exit(main())
