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


# ---------------------------------------------------------------- movement
# Input bits are those of the *held* byte of PlayerInput ($FFF310 high
# byte): 0 up, 1 down, 2 left, 3 right, 5 jump. Pressed = low byte.
UP, DOWN, LEFT, RIGHT, JUMP = 1, 2, 4, 8, 0x20
WALK_ACCEL = 0x2000          # before friction: net +$1000/frame
OVERSPEED_GROUND = 0x18000
SLIDE_FRICTION = 0x1800      # states $11/$12
AIR_ACCEL = 0x1000
AIR_DRAG = 0x800
OVERSPEED_AIR = 0x1A000
MAX_AIR_SPEED = 0x1A000
AIR_HARD_CAP = 0x40000
JUMP_VY = -0x32000           # $FFFCE000; first frame shows -$2F580 after gravity
JUMP_HOLD_FRAMES = 20        # vy re-set while held and counter < $14
LONG_HOLD = 0x26             # counter value that sets PlayerPhysicsFlags bit 3


def _u32(v):
    return v & MASK32


class Player:
    """The fields the movement routines read and write: vx (+$18), vy
    (+$1C), state (+$03), anim (+$0A), PlayerPhysicsFlags ($FFF406),
    jump counter ($FFF405), $FFF456 (nonzero: walk animation locked)."""

    def __init__(self, vx=0, vy=0, state=1, anim=0, flags=0, counter=0, f456=0):
        self.vx, self.vy, self.state, self.anim = _s32(vx), _s32(vy), state, anim
        self.flags, self.counter, self.f456 = flags, counter, f456

    def as_tuple(self):
        return (_s32(self.vx), _s32(self.vy), self.state & 0xFF, self.anim & 0xFF,
                self.flags & 0xFF, self.counter & 0xFF)

    def _set_anim(self, a):          # $00CBE0 (frame/timer reset not modelled)
        self.anim = a & 0xFF

    def _set(self, state, anim):
        self.state = state
        self._set_anim(anim)

    # $00C8E8 ------------------------------------------------------------
    def ground_move(self, held):
        mag = _u32(-self.vx if self.vx < 0 else self.vx)
        d5 = mag > OVERSPEED_GROUND
        idx = held & 0xF
        if idx == DOWN:                                   # $00C92C crouch
            self.vx = ground_friction(self.vx)
            if self.state & 1:
                if self.state != 0x0F:
                    self._set(0x0F, 24)
            elif self.state != 0x10:
                self._set(0x10, 26)
            return
        if idx in (4, 5, 6):                              # $00C9A6
            d3, d0 = 1, 6
            self.state = 4
            self.vx = _s32(self.vx - WALK_ACCEL)
        elif idx in (8, 9, 10):                           # $00C9BA
            d3, d0 = 1, 4
            self.state = 3
            self.vx = _s32(self.vx + WALK_ACCEL)
        else:                                             # $00C94E
            d3 = 0
            if self.state in (0x11, 0x12):                # $00C980
                if self.vx == 0:
                    return
                m = _u32(-self.vx if self.vx < 0 else self.vx)
                if m < SLIDE_FRICTION:
                    self.vx = 0
                else:
                    m -= SLIDE_FRICTION
                    self.vx = _s32(-m) if self.vx < 0 else _s32(m)
                return
            d0 = self.anim
            if self.vx == 0:
                if d0 in (0x14, 0x16) or d0 <= 2:
                    return
                self._stop_anim(d0)
                return
        # $00C9CC
        d2 = 0
        d1 = self.vx
        if d1 < 0:
            d2, d1 = 2, -d1
        d1 = _s32(d1 - GROUND_FRICTION)
        if d1 <= 0 and not d3:
            self.vx = 0
            self._stop_anim(d0)
            return
        d1 = _u32(d1)
        if not self.f456:                                 # $00C9E4
            if ((d2 ^ d0) & 2) or d1 < 0x8000:
                d0 = 18 if d0 & 2 else 16                 # $00C9FA
        if self.anim != d0:                               # $00CA06
            self._set_anim(d0)
            return                                        # vx keeps +-$2000
        if d5:
            d1 = _u32(d1 - 0x2000)
            if d1 < MAX_WALK_SPEED:
                d1 = MAX_WALK_SPEED
        elif d1 >= MAX_WALK_SPEED:
            d1 = MAX_WALK_SPEED
        self.vx = _s32(-d1) if self.vx < 0 else _s32(d1)

    def _stop_anim(self, d0):                             # $00CA42
        if d0 & 2:
            self._set(2, 2)
        else:
            self._set(1, 0)

    # $00C718 (horizontal part) -------------------------------------------
    def air_move(self, held):
        mag = _u32(-self.vx if self.vx < 0 else self.vx)
        d5 = mag > OVERSPEED_AIR
        if held & RIGHT:
            self.vx = _s32(self.vx + AIR_ACCEL)
            if not self.state & 1:
                self.state = (self.state - 1) & 0xFF
            if self.anim & 2:
                self.anim ^= 2
        if held & LEFT:
            self.vx = _s32(self.vx - AIR_ACCEL)
            if self.state & 1:
                self.state = (self.state + 1) & 0xFF
            if not self.anim & 2:
                self.anim ^= 2
        d0 = _u32(-self.vx if self.vx < 0 else self.vx)
        if d0 <= AIR_DRAG:
            self.vx = 0
            return
        d0 -= AIR_DRAG
        if d5:
            d0 = _u32(d0 - 0x1000)
            if d0 < MAX_AIR_SPEED:
                d0 = MAX_AIR_SPEED
            elif d0 >= AIR_HARD_CAP:
                d0 = AIR_HARD_CAP
        elif d0 >= MAX_AIR_SPEED:
            d0 = MAX_AIR_SPEED
        self.vx = _s32(-d0) if self.vx < 0 else _s32(d0)

    # $00C834 -----------------------------------------------------------
    def jump_start(self, pressed):
        if not pressed & JUMP:
            return False
        if self.flags & 1:
            return False
        self.flags |= 1
        old_vy = _u32(self.vy)
        self.vy = JUMP_VY
        st = self.state
        if st >= 0x1D:                                    # from a slide
            d1 = AIR_HARD_CAP if old_vy >= AIR_HARD_CAP else old_vy
            self.vx = _s32(d1) if st & 1 else _s32(-d1)
            self._set(*((7, 8) if st & 1 else (8, 10)))
        elif 3 <= st < 5:
            self._set(*((7, 8) if st & 1 else (8, 10)))
        else:
            self._set(*((5, 12) if st & 1 else (6, 14)))
        return True

    # $00C8A8 -----------------------------------------------------------
    def jump_hold(self, held):
        if self.flags & 4 or not held & JUMP:
            self.flags |= 7
            return
        self.counter = (self.counter + 1) & 0xFF
        if self.counter < JUMP_HOLD_FRAMES:
            self.vy = JUMP_VY
        if self.counter > LONG_HOLD:
            self.flags |= 7
        elif self.counter == LONG_HOLD:
            self.flags |= 8
