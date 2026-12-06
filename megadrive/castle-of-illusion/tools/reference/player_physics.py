"""Reference models of player physics routines.

Each function cites the ROM routine it models. Verified two ways:
* executing the ROM routine on an emulated 68000 for many inputs
  (tests/regression/test_routines.py);
* per-frame velocities observed in a full emulator run matching these steps
  (tests/integration/test_emulator_frames.py, docs/player.md).
"""

MASK32 = 0xFFFFFFFF


def _s32(v):
    v &= MASK32
    return v - (1 << 32) if v & 0x80000000 else v


GRAVITY_RISING = 0x2A80     # vy < 0
GRAVITY_FALLING = 0x2800    # 0x12C0 + 0x1540, vy >= 0, $FFF406 bit 3 clear
GRAVITY_FALLING_ALT = 0x1540  # vy >= 0, $FFF406 bit 3 set
MAX_FALL_SPEED = 0x60000
GROUND_FRICTION = 0x1000
MAX_WALK_SPEED = 0x16000


def apply_gravity(vy: int, flag_f406_bit3: bool) -> int:
    """$00BB2A: new (0x1C,a0) from the old one."""
    vy = _s32(vy)
    if vy < 0:
        vy = _s32(vy + GRAVITY_RISING)
    elif flag_f406_bit3:
        vy = _s32(vy + GRAVITY_FALLING_ALT)
    else:
        vy = _s32(vy + GRAVITY_FALLING)
    return MAX_FALL_SPEED if vy >= MAX_FALL_SPEED else vy


def ground_friction(vx: int) -> int:
    """$00B53A: new (0x18,a0). Magnitude -= $1000 (unsigned arithmetic on
    the absolute value), zero if that underflows or hits 0, capped at
    $16000, original sign restored."""
    vx = _s32(vx)
    mag = (-vx if vx < 0 else vx) & MASK32
    if mag <= GROUND_FRICTION:          # subi.l; bls (unsigned <= 0)
        return 0
    mag -= GROUND_FRICTION
    if mag >= MAX_WALK_SPEED:            # cmpi.l; bcs (unsigned)
        mag = MAX_WALK_SPEED
    return _s32(-mag) if vx < 0 else mag
