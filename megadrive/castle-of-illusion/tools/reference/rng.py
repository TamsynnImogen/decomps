"""Reference model of the game's random number generator ($00D506).

Derived from the instruction listing; verified against the ROM routine
executed on an emulated 68000 (tests/regression/test_routines.py).
The native engine's Rust implementation is tested against the same vectors.
"""

MASK32 = 0xFFFFFFFF
DEFAULT_SEED = 0x2A6D3651      # used when the stored seed is zero
SEED_ADDR = 0xFFFF00            # long in work RAM


def next_seed(seed: int) -> int:
    s = seed or DEFAULT_SEED
    d1 = ((((s << 2) + 1 + s) << 3) + s) & MASK32        # 41*s + 8
    d0 = (s & 0xFFFF0000) | (d1 & 0xFFFF)
    d0 = (d0 + 1) & MASK32
    d0 = ((d0 & 0xFFFF) << 16) | (d0 >> 16)              # swap d0
    d1 = ((d1 & 0xFFFF) << 16) | (d1 >> 16)              # swap d1
    return (d0 & 0xFFFF0000) | ((d0 + d1) & 0xFFFF)      # add.w d1,d0
