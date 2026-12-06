"""Sound data formats (tools/assets/sound.py): every song and effect parses
with the command lengths read from the Z80 driver, sequence elements never
overlap except at the one known stray jump, and the music voices fill the
voice bank exactly."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "assets")]


def bank(rom):
    import sound
    return sound, sound.SoundBank(rom.data)


def test_tables(rom):
    sound, sb = bank(rom)
    assert len(sb.songs) == 27                      # 31 entries, 4 empty
    assert sorted(set(range(0x81, 0xA0)) - set(sb.songs)) == [0x8D, 0x8F, 0x95, 0x97]
    assert len(sb.effects) == 40                    # $A0-$C6 and $C8
    # $92 is the only song in Z80 RAM (the $1900 block)
    assert [s for s, v in sb.songs.items() if v["z80"] < 0x8000] == [0x92]


def test_voices_fill_voice_bank(rom):
    sound, sb = bank(rom)
    # 48 voices of 25 bytes end exactly where the Z80 driver image starts
    assert sound.VOICE_BANK + sb.music_voice_count * sound.VOICE_SIZE == 0x0784B0
    assert sorted(set(range(48)) - sb.music_voices_used) == [19, 25, 27]


def test_sequences_are_consistent(rom):
    sound, sb = bank(rom)
    # the control track of song $90 ends with a jump into song $81's header;
    # its jump word shares its last byte with the next track's first byte
    assert [(s, t) for s, t, _ in sb.stray] == [(0xC50D, 0x80F2)]
    assert sb.starts & sb.inner == {0x07450F}
    assert sb.problems == ["1 element starts fall inside another element, first $07450F"]


def test_coverage_of_sound_regions(rom):
    sound, sb = bank(rom)
    gaps = []
    pos = sound.SEQ_BANK
    for lo, hi in sound.merged(sb.ranges) + [[0x079EE0, 0x079EE0]]:
        if lo > pos:
            gaps.append((pos, lo))
        pos = max(pos, hi)
    # driver image (code, not sound data) sits between the bank and the
    # $0F00 block
    gaps = [g for g in gaps if g != (0x0784B0, 0x0793A0)]
    assert gaps == [
        (0x070008, 0x07003E),   # bank-header words for rst $20 slots never used
        (0x072393, 0x072394),   # unreferenced: duplicate return
        (0x074036, 0x074057),   # unreferenced sequence
        (0x074438, 0x074463),   # unreferenced sequence
        (0x077FAB, 0x078000),   # $FF fill to the bank end
        (0x079AB0, 0x079AB6),   # second track entry beyond effect $C1's count
        (0x079C1F, 0x079C20),   # last byte of the $0F00 block
    ]
    assert sound.unreferenced_sequences(sb) == [
        (0x072393, 0x072394), (0x074036, 0x074057), (0x074438, 0x074463)]
