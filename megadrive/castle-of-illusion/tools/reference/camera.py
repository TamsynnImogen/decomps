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
