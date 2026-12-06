"""Reference model of the gameplay camera (plane A), from the ROM.

Dead zone ($00F762): the round header's words at +6..+12 (copied to
$FF9820: X high, X low, Y high, Y low edge, screen pixels). The player's
screen position past an edge is the camera's step for the frame
($FFFA9E X, $FFFA9C Y); inside the window the step is 0.

Apply ($00F872, plane A state block at $FFFA80): position += step,
clamped to the bounds $00EEAC sets from the plane's size: X to
[min_x, width*16-320], Y to [0, rows*16-224], where min_x is the start X
when the header flags it (bit 31), else 0.

Not modelled: rounds whose routine-table entry ($00F6FE, $FF9808) drives
the camera itself (auto-scroll, the raster scenes), and screen shake,
which offsets the camera only while it is drawn ($0019B4) and restores it
next frame.
"""

from __future__ import annotations


def dead_zone_step(screen: int, high: int, low: int) -> int:
    """$00F780: the step for one axis."""
    if screen - high >= 0:
        return screen - high
    if screen - low < 0:
        return screen - low
    return 0


def follow(cam_x: int, cam_y: int, px: int, py: int, zone, bounds):
    """One frame. zone = (x_high, x_low, y_high, y_low);
    bounds = (min_y, min_x, max_y, max_x) as at $FFFAA0."""
    xh, xl, yh, yl = zone
    min_y, min_x, max_y, max_x = bounds
    sx = dead_zone_step(px - cam_x, xh, xl)
    sy = dead_zone_step(py - cam_y, yh, yl)
    return (min(max(cam_x + sx, min_x), max_x),
            min(max(cam_y + sy, min_y), max_y))


def _asr(v: int, n: int) -> int:
    """asr.w on a 16-bit value."""
    v &= 0xFFFF
    return ((v ^ 0x8000) - 0x8000) >> n & 0xFFFF


def _divu(v: int, d: int) -> int:
    return (v & 0xFFFF) // d & 0xFFFF


def plane_b_target(routine: int, ax: int, ay: int):
    """Plane B's target (x, y) for the $FF9802 routine (table $00FB20)
    given plane A's camera; None for an axis the routine leaves alone."""
    m = lambda v, k: (v * k) & 0xFFFF
    return {
        0: (None, None),
        1: (_asr(ax, 1), _asr(m(ay, 7), 3)),
        2: (_asr(ax, 1), _asr(ay, 1)),
        3: (_asr(ax, 1), _divu(ay, 11)),
        4: (_asr(ax, 1), None),
        5: (ax, ay),
        6: (_asr(m(ax, 7), 3), ay),
        7: (_asr(ax, 1), _divu(m(ay, 2), 3)),
        8: (_asr(ax, 1), _asr(ay, 1)),
        9: (ax, ay),
        10: (_asr(m(ax, 5), 2), ay),
        11: (_asr(ax, 2), _divu(m(ay, 2), 5)),
    }[routine]


def follow_plane_b(bx: int, by: int, step_y_prev: int, routine: int, ax: int, ay: int, bounds,
                   clamp: bool = True):
    """One frame of plane B ($00FB10 then $00F872 with a6 = $FFFAC0).
    bounds = plane B's (min_y, min_x, max_y, max_x) at $FFFAE0. A routine
    that leaves Y alone reuses the previous Y step (+$1C is not
    rewritten), which is 0 in practice. With bit 0 of $FF9800 set
    ($00F7B4) the steps are added without the clamp (and the per-line
    scroll paths that follow are not modelled here): clamp=False."""
    tx, ty = plane_b_target(routine, ax, ay)
    sx = 0 if tx is None else (tx - bx)
    sy = step_y_prev if ty is None else (ty - by)
    min_y, min_x, max_y, max_x = [(v ^ 0x8000) - 0x8000 for v in bounds]
    s16 = lambda v: ((v & 0xFFFF) ^ 0x8000) - 0x8000
    nx, ny = s16(bx + sx), s16(by + sy)
    if clamp:
        nx, ny = min(max(nx, min_x), max_x), min(max(ny, min_y), max_y)
    return nx & 0xFFFF, ny & 0xFFFF
