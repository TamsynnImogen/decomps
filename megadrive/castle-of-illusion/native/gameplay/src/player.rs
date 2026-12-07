//! The player object: `PlayerHandler` ($00AEA2) and everything it calls up
//! to the camera, hand-translated from the disassembly
//! (disassembly/m68k/generated/coi.s, $00AEA2-$00CF30).
//!
//! Each function names the routine it translates. The work RAM layout is
//! the original's (`crate::state`), so tests/routine_cases.rs checks every
//! call byte for byte against the ROM routine executed on the same RAM.
//!
//! Two places need the 68000's `d1` register: the animation frame
//! compares at $00C4D6 and $00C522 compare a *word* after loading only a
//! byte into d1, so bits 8-15 are whatever d1 last held (usually a
//! platform box coordinate left by $0091A6). `Game::d1` follows d1 through
//! the routines that can run before those compares in the same call.
//!
//! Paths not translated yet call `Game::untranslated` and stop there.

use crate::player_input;
use crate::state::addr::*;
use crate::state::obj::*;
use crate::state::Game;

const P: u16 = PLAYER;

/// HitBoxes ($0699CE): 4 signed bytes per entry (top, height, left, width).
pub const HIT_BOXES: u32 = 0x0699CE;
/// Player animation table (dat_021A56).
pub const PLAYER_ANIMS: u32 = 0x021A56;
/// Thrown-item and sparkle animation table (dat_06A194).
pub const ITEM_ANIMS: u32 = 0x06A194;

// ------------------------------------------------------------ slot fields

fn state(g: &Game) -> u8 {
    g.ram.u8(P + STATE)
}
fn set_state(g: &mut Game, v: u8) {
    g.ram.set_u8(P + STATE, v);
}
/// `btst #0,(3,a0)`: odd states face right, even ones left.
fn state_odd(g: &Game) -> bool {
    state(g) & 1 != 0
}
fn vx(g: &Game) -> i32 {
    g.ram.i32(P + VX)
}
fn vy(g: &Game) -> i32 {
    g.ram.i32(P + VY)
}
fn set_vx(g: &mut Game, v: i32) {
    g.ram.set_i32(P + VX, v);
}
fn set_vy(g: &mut Game, v: i32) {
    g.ram.set_i32(P + VY, v);
}
fn x(g: &Game) -> i32 {
    g.ram.i32(P + X)
}
fn y(g: &Game) -> i32 {
    g.ram.i32(P + Y)
}
fn set_x(g: &mut Game, v: i32) {
    g.ram.set_i32(P + X, v);
}
fn set_y(g: &mut Game, v: i32) {
    g.ram.set_i32(P + Y, v);
}
/// Pixel part (`move.w (0x10,a0)`).
fn xw(g: &Game) -> u16 {
    g.ram.u16(P + X)
}
fn yw(g: &Game) -> u16 {
    g.ram.u16(P + Y)
}
fn held(g: &Game) -> u8 {
    g.ram.u8(PLAYER_INPUT)
}
fn input_word(g: &Game) -> u16 {
    g.ram.u16(PLAYER_INPUT)
}
fn pressed_shot(g: &Game) -> bool {
    g.ram.btst(PLAYER_INPUT_PRESSED, 4)
}
fn physics_flags(g: &Game) -> u8 {
    g.ram.u8(PLAYER_PHYSICS_FLAGS)
}
/// Unsigned magnitude as `move.l / bpl / neg.l` computes it.
fn mag(v: i32) -> u32 {
    if v < 0 { v.wrapping_neg() as u32 } else { v as u32 }
}
fn sext8(b: u8) -> u16 {
    b as i8 as i16 as u16
}

// ------------------------------------------------------------ d1 tracking

impl Game<'_> {
    fn d1_byte(&mut self, v: u8) {
        self.d1 = (self.d1 & !0xFF) | v as u32;
    }
    fn d1_word(&mut self, v: u16) {
        self.d1 = (self.d1 & !0xFFFF) | v as u32;
    }
}

// ================================================================ handler

/// What `PlayerHandler` hands to the camera ($00F6E4) at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraCall {
    /// `jmp sub_00F6E4` with the player's position.
    Normal,
    /// State $1F ($00AF3A): the camera follows the position saved when
    /// the try was lost ($FFF342/$FFF344); the player's own is restored
    /// afterwards.
    AtDeathPosition,
}

/// PlayerHandler ($00AEA2) up to, but not including, the camera.
pub fn player_handler_body(g: &mut Game) -> CameraCall {
    read_player_input(g);
    let t = g.ram.u16(THROW_TIMER).wrapping_sub(1);
    g.ram.set_u16(THROW_TIMER, if (t as i16) < 0 { 0 } else { t });
    if g.ram.bclr(P + STATUS, 2) {
        // loc_00AEFE: the try is lost
        g.ram.set_u16(TRY_LOST_TIMER, 0x50);
        g.ram.set_u8(INVINCIBILITY_TIMER, 0x52);
        g.play_sound(0x8A);
        g.ram.set_u8(PLAYER_HANGING, 0);
        g.ram.set_u8(HANG_COOLDOWN, 0);
        set_anim_state(g, 0x1F, 52); // sub_00CBA0
        anim_step(g, P);
        g.ram.set_u16(P + ART, 0x8040);
        g.ram.set_u16(DEATH_X, xw(g));
        g.ram.set_u16(DEATH_Y, yw(g));
        return CameraCall::Normal;
    }
    g.ram.set_u8(BOUNCE_ARMED, 0);
    invincibility_blink(g);
    hang_check(g);
    dispatch_state(g);
    g.ram.set_u8(KEEP_VX, 0);
    g.ram.set_u8(PLAYER_SPRUNG, 0);
    build_player_boxes(g);
    if state(g) == 0x1F {
        return CameraCall::AtDeathPosition;
    }
    crush_check(g);
    water_entry(g);
    hit_check(g);
    pit_check(g);
    check_9864(g);
    check_f45a(g);
    CameraCall::Normal
}

/// tbl_00AF5C through ObjDispatchStateAbs ($001C74).
fn dispatch_state(g: &mut Game) {
    match state(g) {
        0 => player_init(g),
        1 | 2 => {
            // sub_00B0A8: standing
            clear_vx_unless_kept(g);
            ground_physics(g);
            throw_check(g);
            edge_check(g);
            anim_step(g, P);
        }
        3 | 4 => {
            // sub_00B0BC: walking
            ground_physics(g);
            throw_check(g);
            anim_step(g, P);
        }
        5 | 6 => {
            // sub_00B0C8: jumping
            air_physics(g);
            air_throw_check(g);
            anim_jump(g);
        }
        7 | 8 => {
            // sub_00B0D4: falling
            air_physics(g);
            fall_throw_check(g);
            anim_fall(g);
        }
        9 | 10 => {
            // sub_00B0E0
            air_physics(g);
            air_throw_check(g);
            anim_c476(g);
        }
        0x0B | 0x0C => {
            // sub_00B0EC
            air_physics(g);
            fall_throw_check(g);
            anim_c43e(g);
        }
        0x0D | 0x0E => {
            // sub_00B0F8
            clear_vx_unless_kept(g);
            ground_physics(g);
            throw_check(g);
            sub_00baa8(g);
            anim_step(g, P);
        }
        0x0F | 0x10 => {
            // sub_00B10C: crouching
            clear_vx_unless_kept(g);
            ground_physics(g);
            crouch_throw_check(g);
            anim_step(g, P);
        }
        0x11 | 0x12 => {
            // sub_00B11C: landing stance
            ground_physics(g);
            throw_check(g);
            anim_c382(g);
        }
        0x13 | 0x14 => player_bounce_state(g),
        0x15 | 0x16 | 0x1B | 0x1C => {
            // sub_00B15A / sub_00B17E: throwing on the ground
            stand_physics(g);
            throw_end(g);
            anim_step(g, P);
        }
        0x17 | 0x18 => {
            // sub_00B166
            air_physics(g);
            throw_end(g);
            anim_c5b6(g);
        }
        0x19 | 0x1A => {
            // sub_00B172
            air_physics(g);
            throw_end(g);
            anim_c570(g);
        }
        0x1D | 0x1E => {
            // sub_00B18A: sliding
            slide_physics(g);
            anim_step(g, P);
        }
        0x1F | 0x20 => try_lost(g),
        0x21 | 0x22 => fall_death(g),
        0x23 | 0x24 => hurt(g),
        0x25 | 0x26 => hanging(g),
        0x27 | 0x28 => {
            // sub_00B292: swimming
            swim_bubbles(g);
            player_swim_move(g);
            route_start(g);
            anim_step(g, P);
        }
        0x29 | 0x2A => route_follow(g),
        0x2B | 0x2C => crushed(g),
        0x2D | 0x2E => sub_00b386(g),
        0x2F => sub_00b3cc(g),
        0x30 => sub_00b404(g),
        0x31 => sub_00b460(g),
        0x32 => sub_00b47c(g),
        _ => g.untranslated("tbl_00AF5C beyond its 51 entries"),
    }
}

/// sub_00AFC2: state 0, placed at the round's start position.
fn player_init(g: &mut Game) {
    let level = g.ram.u16(CURRENT_LEVEL);
    let round = g.ram.u16(CURRENT_ROUND);
    let rom = g.rom();
    // dat_00B028: per level a 16-bit pointer to (y, x) word pairs
    let table = rom.u16(0x00B028 + (level as u32 * 2 & 0xFFFF)) as u32;
    let p = table + (round as u32 * 4 & 0xFFFF);
    let (sy, sx) = (rom.u16(p), rom.u16(p + 2));
    g.ram.set_u16(P + Y, sy);
    g.ram.set_u16(P + X, sx);
    g.ram.set_u16(P + ART, art_word(g, 0x40));
    g.ram.set_u32(P + ANIM_TABLE, PLAYER_ANIMS);
    g.ram.set_u8(P + FLAGS, 0x12);
    set_anim_state(g, 7, 8); // sub_00CAEE
    g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 7);
    g.ram.set_u16(PLAYER_INPUT, 0);
    // jmp sub_00B0D4
    air_physics(g);
    fall_throw_check(g);
    anim_fall(g);
}

/// Level 5, and level 3 from round 8, use the high-priority art word
/// ($00AFEA, $00CC92).
fn art_word(g: &Game, base: u16) -> u16 {
    let level = g.ram.u16(CURRENT_LEVEL);
    if level == 5 || (level == 3 && g.ram.u16(CURRENT_ROUND) >= 8) {
        base | 0x8000
    } else {
        base
    }
}

// ================================================================ input

/// ReadPlayerInput ($00CE3C), via the verified model in player_input.
fn read_player_input(g: &mut Game) {
    let joy = g.ram.u16(JOY_HELD);
    let swap = g.ram.u8(INPUT_SWAP_FLAGS);
    let config = match g.ram.u8(CONTROL_CONFIG) {
        0 => player_input::ControlConfig::JumpOnC,
        1 => player_input::ControlConfig::JumpOnA,
        2 => player_input::ControlConfig::JumpOnB,
        _ => {
            g.untranslated("ReadPlayerInput: ControlConfig > 2");
            return;
        }
    };
    let w = player_input::map_word(
        joy,
        player_input::SwapFlags { up_down: swap & 1 != 0, left_right: swap & 2 != 0 },
        g.ram.u8(INPUT_MAPPING_OFF) != 0,
        config,
    );
    g.ram.set_u16(PLAYER_INPUT, w);
}

// ================================================================ per-frame checks

/// sub_00B794: count the invincibility timer down and blink (flags bit 2
/// hides the sprite on even counts).
fn invincibility_blink(g: &mut Game) {
    if g.ram.u8(HIT_STUN) != 0 {
        return;
    }
    let t = g.ram.u8(INVINCIBILITY_TIMER);
    if t == 0 {
        return;
    }
    g.ram.set_u8(INVINCIBILITY_TIMER, t - 1);
    g.ram.bclr(P + FLAGS, 2);
    if t & 1 == 0 {
        g.ram.bset(P + FLAGS, 2);
    }
}

/// sub_00B6DC: start hanging when PlayerHanging is set (by the object
/// being grabbed), else count the cooldown down.
fn hang_check(g: &mut Game) {
    if g.ram.u8(PLAYER_HANGING) == 0 {
        let c = g.ram.u8(HANG_COOLDOWN);
        if c != 0 {
            g.ram.set_u8(HANG_COOLDOWN, c - 1);
        }
        return;
    }
    if g.ram.u8(HANG_COOLDOWN) != 0 {
        return;
    }
    set_vx(g, 0);
    set_vy(g, 0);
    g.ram.set_u8(HANG_COOLDOWN, 8);
    set_anim_state(g, 0x25, 56); // sub_00CBC8
    g.ram.set_u8(P + FRAME, 0x32);
    if g.ram.u16(CURRENT_LEVEL) == 3 {
        load_palette(g, 0x068DEA);
        g.play_sound(0xA5);
    }
    hang_pose(g);
}

/// loc_00B72E: pose from the held object's frame.
fn hang_pose(g: &mut Game) {
    let a1 = g.ram.u32(HANG_OBJECT);
    set_state(g, 0x25);
    let mut d0 = 56u8;
    let d5 = g.read_u8(a1.wrapping_add(FRAME as u32));
    if (9..0x1A).contains(&d5) {
        d0 = 58;
        set_state(g, 0x26);
    }
    let d1 = g.rom().u8(0x00B772 + d5 as u32);
    if d1 == g.ram.u8(P + FRAME) && d0 == g.ram.u8(P + ANIM) {
        return;
    }
    g.ram.set_u8(P + FRAME, d1);
    g.ram.set_u8(P + ANIM, d0);
    anim_refresh(g, P);
}

/// sub_00B56C: RAM_F452 set (crushed): state $2B.
fn crush_check(g: &mut Game) {
    if g.ram.u8(RAM_F452) == 0 || state(g) == 0x2B {
        return;
    }
    set_vy(g, 0);
    set_vx(g, 0);
    set_state(g, 0x2B);
    g.ram.set_u16(P + COUNTER, 0);
    g.ram.set_u8(P + STEP, 0x81);
    g.ram.set_u8(PLAYER_DYING, 1);
}

/// sub_00B6A6: first frame in water: swimming state.
fn water_entry(g: &mut Game) {
    if g.ram.u8(IN_WATER) == 0 || g.ram.u8(WATER_ENTERED) != 0 {
        return;
    }
    g.ram.set_u8(WATER_ENTERED, 1);
    let (s, a) = if state_odd(g) { (0x27, 68) } else { (0x28, 70) };
    set_state(g, s);
    player_set_anim(g, P, a);
    anim_refresh(g, P);
}

/// sub_00CA4A: a hit was registered ($FFF444 bit 0): hurt state.
fn hit_check(g: &mut Game) {
    if !g.ram.bclr(HIT_PENDING, 0) {
        return;
    }
    g.ram.set_u8(HIT_STUN, 1);
    g.ram.set_u8(P + COUNTER, 0x7F);
    set_anim_state(g, 0x23, 54); // sub_00CBBE
    anim_refresh(g, P);
}

/// sub_00CA64: fell into a pit.
fn pit_check(g: &mut Game) {
    if !g.ram.bclr(PIT_CONTACT, 0) || g.ram.u8(PLAYER_DYING) != 0 {
        return;
    }
    g.play_sound(0xA6);
    lose_life_now(g);
    g.ram.set_u8(PLAYER_DYING, 1);
    g.ram.set_u16(P + COUNTER, 0x28);
    if state_odd(g) {
        set_anim_state(g, 0x21, 60); // sub_00CBAA
    } else {
        set_anim_state(g, 0x22, 62); // sub_00CBB4
    }
    anim_refresh(g, P);
}

/// sub_00B4F4.
fn check_9864(g: &mut Game) {
    if g.ram.u8(RAM_9864) == 0 || g.ram.bset(RAM_9864, 1) {
        return;
    }
    let (d0, d1) = if state_odd(g) { (64, 45) } else { (66, 46) };
    g.ram.set_u8(PLAYER_DYING, 1);
    set_state(g, d1);
    player_set_anim(g, P, d0);
    if g.ram.u8(INVINCIBILITY_TIMER) == 0 {
        damage_player(g);
    }
}

/// sub_00B494.
fn check_f45a(g: &mut Game) {
    if !g.ram.bclr(RAM_F45A, 0) {
        return;
    }
    g.ram.set_u16(P + COUNTER, 0);
    g.ram.set_u8(PLAYER_DYING, 1);
    if yw(g) == 0x1D0 {
        g.ram.set_u16(P + VX + 2, 0);
        set_state(g, 0x30);
        loc_00b438(g);
        return;
    }
    let mut d0 = 8;
    if physics_flags(g) != 0 {
        if !state_odd(g) {
            d0 = 10;
        }
    } else {
        set_vx(g, 0);
        if xw(g) >= 0xF0 {
            d0 = 10;
        }
    }
    player_set_anim(g, P, d0);
    g.ram.set_u8(P + FRAME, 2);
    set_state(g, 0x2F);
    anim_refresh(g, P);
}

// ================================================================ power, tries, HUD

/// DamagePlayer ($0092EE).
pub fn damage_player(g: &mut Game) {
    g.ram.set_u8(INVINCIBILITY_TIMER, 0x5B);
    let p = g.ram.u16(PLAYER_POWER).wrapping_sub(1);
    g.ram.set_u16(PLAYER_POWER, p);
    if p == 0 {
        g.ram.bset(P + STATUS, 2);
        let t = g.ram.u16(PLAYER_TRIES).wrapping_sub(1);
        g.ram.set_u16(PLAYER_TRIES, t);
        hud_tries(g);
    }
    g.play_sound(0xA3);
    hud_power(g);
}

/// LoseLifeNow ($00BD6A).
fn lose_life_now(g: &mut Game) {
    g.ram.set_u16(PLAYER_POWER, 0);
    let t = g.ram.u16(PLAYER_TRIES).wrapping_sub(1);
    g.ram.set_u16(PLAYER_TRIES, t);
    hud_tries(g);
    hud_power(g);
}

/// sub_009C06: two HUD digit tiles for a value below 100.
fn hud_digits(g: &mut Game, v: u16) -> u32 {
    g.d1 = 10;
    let (mut d0, mut tens) = (v, 0u16);
    loop {
        let (r, borrow) = d0.overflowing_sub(10);
        d0 = r;
        if borrow {
            break;
        }
        tens += 1;
    }
    let lo = d0.wrapping_add(0x801A);
    let hi = tens.wrapping_add(0x8010);
    (hi as u32) << 16 | lo as u32
}

/// sub_009BE4: tries (capped at 10) to the HUD.
fn hud_tries(g: &mut Game) {
    let mut d0 = g.ram.u16(PLAYER_TRIES);
    if d0 >= 10 {
        d0 = 10;
        g.ram.set_u16(PLAYER_TRIES, 10);
    }
    let v = hud_digits(g, d0);
    g.ram.set_u32(HUD_TRIES, v);
    g.ram.bset(HUD_DIRTY, 1);
}

/// sub_009C20: throwable items (capped at 30) to the HUD.
fn hud_items(g: &mut Game) {
    let mut d0 = g.ram.u16(THROW_ITEMS);
    if d0 >= 30 {
        d0 = 30;
        g.ram.set_u16(THROW_ITEMS, 30);
    }
    let v = hud_digits(g, d0);
    g.ram.set_u32(HUD_ITEMS, v);
    g.ram.bset(HUD_DIRTY, 2);
}

/// sub_009BB0: POWER stars (capped at 5) to the HUD.
fn hud_power(g: &mut Game) {
    g.d1 = 0x807D;
    let mut d0 = g.ram.u16(PLAYER_POWER);
    if d0 > 5 {
        d0 = 5;
        g.ram.set_u16(PLAYER_POWER, 5);
    }
    for i in 0..5u16 {
        d0 = d0.wrapping_sub(1);
        let tile = if (d0 as i16) >= 0 { 0x807C } else { 0x807D };
        g.ram.set_u16(POWER_HUD + 2 * i, tile);
    }
    g.ram.bset(HUD_DIRTY, 0);
}

// ================================================================ boxes

/// sub_009436 (twice from sub_00942C): (top, bottom, left, right) from
/// the slot position and a 4-byte HitBoxes entry. Leaves d1 = $FFFF.
fn write_box(g: &mut Game, a0: u16, entry: u32, dst: u16) {
    let rom = g.rom();
    let mut d0 = g.ram.u16(a0 + Y);
    for i in 0..2 {
        d0 = d0.wrapping_add(sext8(rom.u8(entry + i)));
        g.ram.set_u16(dst + 2 * i as u16, d0);
    }
    let mut d0 = g.ram.u16(a0 + X);
    for i in 2..4 {
        d0 = d0.wrapping_add(sext8(rom.u8(entry + i)));
        g.ram.set_u16(dst + 2 * i as u16, d0);
    }
    g.d1 = 0xFFFF;
}

fn hit_box_entry(g: &Game, slot: u16, field: u16) -> u32 {
    HIT_BOXES + g.ram.u8(slot + field) as u32 * 4
}

/// BuildPlayerBoxes ($00941E).
fn build_player_boxes(g: &mut Game) {
    let body = hit_box_entry(g, P, BODY_BOX);
    write_box(g, P, body, PLAYER_BODY_BOX);
    let attack = hit_box_entry(g, P, ATTACK_BOX);
    write_box(g, P, attack, PLAYER_ATTACK_BOX);
}

/// sub_009446: the box used against platforms: (y-32, y, x-8, x+8)
/// (dat_009450).
fn build_platform_probe_box(g: &mut Game) {
    write_box(g, P, 0x009450, PLATFORM_PROBE_BOX);
}

/// sub_0091A6: does the platform probe box overlap slot a1's body box?
fn platform_box_overlaps(g: &mut Game, a1: u16) -> bool {
    let e = hit_box_entry(g, a1, BODY_BOX);
    let rom = g.rom();
    let b = |i: u32| sext8(rom.u8(e + i));
    let top = g.ram.u16(PLATFORM_PROBE_BOX);
    let bottom = g.ram.u16(PLATFORM_PROBE_BOX + 2);
    let left = g.ram.u16(PLATFORM_PROBE_BOX + 4);
    let right = g.ram.u16(PLATFORM_PROBE_BOX + 6);
    let d0 = g.ram.u16(a1 + Y).wrapping_add(b(0));
    let d1 = d0.wrapping_add(b(1));
    g.d1_word(d1);
    if top > d1 || bottom < d0 {
        return false;
    }
    let d0 = g.ram.u16(a1 + X).wrapping_add(b(2));
    let d1 = d0.wrapping_add(b(3));
    g.d1_word(d1);
    !(left > d1 || right < d0)
}

/// sub_0093DA: is the point (player + (dx, dy)) inside slot a1's body box?
fn point_in_body(g: &mut Game, a1: u16, dy: i16, dx: i16) -> bool {
    let e = hit_box_entry(g, a1, BODY_BOX);
    let rom = g.rom();
    let b = |i: u32| sext8(rom.u8(e + i));
    g.d1 = dy as i32 as u32;
    let py = (dy as u16).wrapping_add(yw(g));
    g.d1_word(py);
    let mut d5 = g.ram.u16(a1 + Y).wrapping_add(b(0));
    if py < d5 {
        return false;
    }
    d5 = d5.wrapping_add(b(1));
    if d5 < py {
        return false;
    }
    let px = (dx as u16).wrapping_add(xw(g));
    let mut d5 = g.ram.u16(a1 + X).wrapping_add(b(2));
    if px < d5 {
        return false;
    }
    d5 = d5.wrapping_add(b(3));
    d5 >= px
}

// ================================================================ map collision

/// GetCollisionType ($009454): the collision type of the map block at the
/// slot's position + (dx, dy) pixels; 0 off the top or left edge.
pub fn collision_type(g: &mut Game, a0: u16, dy: i16, dx: i16) -> u8 {
    g.d1 = dy as i32 as u32;
    let y = (dy as u16).wrapping_add(g.ram.u16(a0 + Y));
    g.d1_word(y);
    if (y as i16) < 0 {
        return 0;
    }
    let x = (dx as u16).wrapping_add(g.ram.u16(a0 + X));
    if (x as i16) < 0 {
        return 0;
    }
    let row = (y >> 4) as u32 * g.ram.u16(LEVEL_MAP_WIDTH) as u32;
    let index = ((x >> 4) as u32).wrapping_add(row) as u16 as i16;
    let map = g.ram.u32(LEVEL_MAP_PTR);
    let block = g.read_u8(map.wrapping_add(index as i32 as u32));
    g.d1 = block as u32;
    g.ram.u8(COLLISION_TYPES + block as u16)
}

/// `bset d4,(FloorContact).w` + the shared landing (loc_00BF2E).
fn land(g: &mut Game, d4: u8) {
    set_vy(g, 0);
    g.ram.bset(FLOOR_CONTACT, d4);
    g.ram.set_u8(JUMP_HOLD_COUNTER, 0);
    g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 0);
}

/// ProbeFloor ($00BED0) and the floor table tbl_00BEE2.
fn probe_floor(g: &mut Game, d4: u8, dy: i16, dx: i16) {
    let t = collision_type(g, P, dy, dx);
    floor_table(g, d4, t);
}

fn floor_table(g: &mut Game, d4: u8, t: u8) {
    match t {
        1 | 8 => floor_solid(g, d4),
        2 => {
            // sub_00BF06: one-way floor, only when falling onto it from
            // above a 16-pixel boundary
            let v = vy(g);
            if v < 0 {
                return;
            }
            let yy = y(g);
            let before = yy.wrapping_sub(v);
            if before & 0xFFFFF == 0 {
                floor_solid(g, d4);
            } else if (before ^ yy) & 1 << 20 != 0 {
                floor_solid(g, d4);
            }
        }
        3 => {
            // sub_00BF40: solid lower half
            if g.ram.btst(P + Y + 1, 3) {
                set_y(g, y(g) & 0xFFF8_0000u32 as i32);
                land(g, d4);
            }
        }
        4 => g.ram.set_u8(SLOPE_CONTACT, 1),
        5 => g.ram.set_u8(SLOPE_CONTACT, 2),
        6 => g.ram.set_u8(PIT_CONTACT, 1),
        14 => {
            // sub_00BF6A: spikes
            if g.ram.u8(SPIKE_BOUNCE) != 0 {
                return;
            }
            if g.ram.u8(INVINCIBILITY_TIMER) == 0 {
                damage_player(g);
            }
            set_vy(g, 0xFFF9_0000u32 as i32);
            g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 0);
            g.ram.set_u8(FLOOR_CONTACT, 0);
            g.ram.set_u8(SPIKE_BOUNCE, 1);
            let a1 = spawn_splash(g);
            let w = g.ram.u16(a1 + Y).wrapping_add(4);
            g.ram.set_u16(a1 + Y, w);
        }
        0 | 7 | 9..=13 | 15..=17 => {}
        _ => g.untranslated("tbl_00BEE2 beyond 18 entries"),
    }
}

/// sub_00BF26.
fn floor_solid(g: &mut Game, d4: u8) {
    set_y(g, y(g) & 0xFFF0_0000u32 as i32);
    land(g, d4);
}

/// ProbeFloorCentre ($00BD9E).
fn probe_floor_centre(g: &mut Game) {
    let t = collision_type(g, P, 0, 0);
    g.ram.set_u16(CENTRE_COLLISION, t as u16);
    match t {
        1 => {
            if g.ram.btst(SLOPE_CONTACT, 1) {
                // loc_00BE66: still on a type-5 slope?
                let d2 = 16u16.wrapping_sub(xw(g) & 0xF);
                if collision_type(g, P, 0, d2 as i16) == 5 && collision_type(g, P, -8, 0) == 5 {
                    g.ram.set_u16(P + X, xw(g).wrapping_add(d2));
                    slope_down(g);
                    return;
                }
            } else if g.ram.btst(SLOPE_CONTACT, 0) {
                let d2 = !(xw(g) & 0xF);
                if collision_type(g, P, 0, d2 as i16) == 4 && collision_type(g, P, -8, 0) == 4 {
                    g.ram.set_u16(P + X, xw(g).wrapping_add(d2));
                    slope_up(g);
                    return;
                }
            }
            centre_table(g);
        }
        4 => slope_up(g),
        5 => slope_down(g),
        _ => centre_table(g),
    }
}

/// loc_00BDBA.
fn centre_table(g: &mut Game) {
    g.ram.set_u8(SLOPE_CONTACT, 0);
    let t = g.ram.u16(CENTRE_COLLISION);
    if t > 0xFF {
        g.untranslated("tbl_00BEE2 beyond 18 entries");
        return;
    }
    floor_table(g, 0, t as u8);
}

/// loc_00BE06: type-4 slide slope.
fn slope_up(g: &mut Game) {
    g.ram.set_u8(SLOPE_CONTACT, 1);
    let d0 = 0xF_0000u32.wrapping_sub(y(g) as u32 & 0xF_0000);
    let d1 = x(g) as u32 & 0xF_0000;
    if d1 < d0 {
        return;
    }
    let d2 = (x(g) as u32 & 0xFFF0_0000).wrapping_add(d0);
    if state(g) != 0x1E {
        set_anim_state(g, 0x1E, 50); // sub_00CB96
    }
    slope_land(g, d2);
}

/// loc_00BE96: type-5 slide slope.
fn slope_down(g: &mut Game) {
    g.ram.set_u8(SLOPE_CONTACT, 2);
    let d0 = y(g) as u32 & 0xF_0000;
    let d1 = x(g) as u32 & 0xF_0000;
    if d0 < d1 {
        return;
    }
    let d2 = (x(g) as u32 & 0xFFF0_0000).wrapping_add(d0);
    if state(g) != 0x1D {
        set_anim_state(g, 0x1D, 48); // sub_00CB8C
    }
    slope_land(g, d2);
}

/// loc_00BE40.
fn slope_land(g: &mut Game, d2: u32) {
    set_x(g, d2 as i32);
    if (vy(g) as u32) >= 0x3_8000 {
        set_vy(g, 0x3_8000);
    }
    g.ram.bset(FLOOR_CONTACT, 3);
    g.ram.set_u8(JUMP_HOLD_COUNTER, 0);
    g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 0);
}

/// ProbeCeiling ($00BF9A) and tbl_00BFA6.
fn probe_ceiling(g: &mut Game, dy: i16, dx: i16) {
    match collision_type(g, P, dy, dx) {
        1 | 3 | 8 => {
            // sub_00BFCA: head bump
            set_y(g, y(g).wrapping_sub(vy(g)));
            set_vy(g, 0);
            g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 7);
            g.play_sound(0xA7);
        }
        7 => {
            // sub_00BFEA
            if collision_type(g, P, -40, 0) == 7 {
                ceiling_kill(g);
            }
        }
        9 => {
            // sub_00C006: head into water
            if g.ram.bset(IN_WATER, 0) || g.ram.u16(CURRENT_ROUND) >= 4 {
                return;
            }
            g.play_sound(0xB0);
            spawn_splash(g);
        }
        13 => ceiling_kill(g),
        0 | 2 | 4..=6 | 10..=12 | 14..=17 => {}
        _ => g.untranslated("tbl_00BFA6 beyond 18 entries"),
    }
}

/// sub_00BFF8.
fn ceiling_kill(g: &mut Game) {
    g.ram.bset(P + STATUS, 2);
    g.ram.set_u8(CEILING_KILL, 1);
}

/// sub_00C022: object $93 (subtype 5) in the first free slot of
/// ObjectSlotsB+$140 (9 slots). Returns the slot address the original
/// leaves in a1 (one past the last slot when all are taken).
fn spawn_splash(g: &mut Game) -> u16 {
    let mut a1 = OBJECT_SLOTS_B + 0x140;
    for _ in 0..9 {
        if g.ram.u16(a1) == 0 {
            g.ram.set_u16(a1, 0x93);
            g.ram.set_u8(a1 + SUBTYPE, 5);
            g.ram.set_u16(a1 + X, xw(g));
            let yy = (yw(g) & 0xFFF8).wrapping_sub(0x20);
            g.ram.set_u16(a1 + Y, yy);
            return a1;
        }
        a1 += 0x40;
    }
    a1
}

/// ProbeWallLeft ($00C058) and tbl_00C064.
fn probe_wall_left(g: &mut Game, dy: i16, dx: i16) {
    let stop = |g: &mut Game| {
        // sub_00C088
        let v = vx(g);
        if v < 0 {
            set_x(g, x(g).wrapping_sub(v));
            set_vx(g, 0);
        }
    };
    match collision_type(g, P, dy, dx) {
        1 | 8 => stop(g),
        3 => {
            if !g.ram.btst(P + Y + 1, 3) {
                stop(g);
            }
        }
        5 => {
            if !g.ram.btst(SLOPE_CONTACT, 1) && physics_flags(g) == 0 {
                stop(g);
            }
        }
        7 => g.ram.set_u8(WALL_HIT, 1),
        0 | 2 | 4 | 6 | 9..=17 => {}
        _ => g.untranslated("tbl_00C064 beyond 18 entries"),
    }
}

/// ProbeWallRight ($00C0BA) and tbl_00C0C6.
fn probe_wall_right(g: &mut Game, dy: i16, dx: i16) {
    let stop = |g: &mut Game| {
        // sub_00C0EA
        let v = vx(g);
        if v >= 0 {
            set_x(g, x(g).wrapping_sub(v));
            set_vx(g, 0);
        }
    };
    match collision_type(g, P, dy, dx) {
        1 | 8 => stop(g),
        3 => {
            if !g.ram.btst(P + Y + 1, 3) {
                stop(g);
            }
        }
        4 => {
            if !g.ram.btst(SLOPE_CONTACT, 2) && physics_flags(g) == 0 {
                stop(g);
            }
        }
        7 => g.ram.set_u8(WALL_HIT, 1),
        0 | 2 | 5 | 6 | 9..=17 => {}
        _ => g.untranslated("tbl_00C0C6 beyond 18 entries"),
    }
}

/// PlayerMoveAndCollide ($00BCB0).
fn player_move_and_collide(g: &mut Game) {
    g.ram.set_u8(FLOOR_CONTACT, 0);
    set_y(g, y(g).wrapping_add(vy(g)));
    probe_floor_centre(g);
    if g.ram.u8(SLOPE_CONTACT) == 0 {
        probe_floor(g, 1, 0, -8);
        probe_floor(g, 2, 0, 8);
        if state(g) <= 2 {
            probe_floor(g, 6, 0, 4);
            probe_floor(g, 7, 0, -4);
        }
    }
    probe_ceiling(g, -32, -8);
    probe_ceiling(g, -32, 8);
    if g.ram.u8(SPIKE_BOUNCE) == 0 && g.ram.btst(P + STATUS, 2) {
        // loc_00BD5E
        g.play_sound(0xA3);
        lose_life_now(g);
        return;
    }
    set_x(g, x(g).wrapping_add(vx(g)));
    for dy in [-2, -16, -32] {
        probe_wall_left(g, dy, -8);
    }
    for dy in [-2, -16, -32] {
        probe_wall_right(g, dy, 8);
    }
    if g.ram.bclr(WALL_HIT, 0) {
        // loc_00BD7A: type 7 slows the player down
        set_vx(g, vx(g) >> 1);
        set_vy(g, vy(g) >> 2);
        g.ram.set_u8(FLOOR_CONTACT, 0xC7);
        g.ram.set_u8(JUMP_HOLD_COUNTER, 0x28);
        g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 0);
    }
}

// ================================================================ platforms

/// sub_00C11C: stand on, bump into or be pushed by platform objects
/// (ObjectSlots with flags bit 5).
fn platforms(g: &mut Game) {
    build_platform_probe_box(g);
    for i in 0..32u16 {
        let a1 = OBJECT_SLOTS + i * 0x40;
        if g.ram.btst(a1 + FLAGS, 5) {
            platform(g, a1);
        }
    }
}

/// sub_00C222: probe one point, collecting hits in d3.
fn platform_probe(g: &mut Game, a1: u16, d3: &mut u8, d4: u8, dy: i16, dx: i16) {
    if point_in_body(g, a1, dy, dx) {
        g.ram.set_u8(ON_PLATFORM, 1);
        *d3 |= 1 << d4;
    }
}

/// sub_00C142.
fn platform(g: &mut Game, a1: u16) {
    g.ram.bclr(a1 + PLATFORM_FLAGS, 0);
    g.ram.set_u8(ON_PLATFORM, 0);
    if !platform_box_overlaps(g, a1) {
        return;
    }
    let mut d3 = 0u8;
    platform_probe(g, a1, &mut d3, 0, 0, 0);
    let rom = g.rom();
    let e = hit_box_entry(g, a1, BODY_BOX);
    let box_top = (rom.i8(e) as i32) << 16;
    if g.ram.btst(a1 + PLATFORM_FLAGS, 2) {
        // loc_00C306: always carried
        if g.ram.u8(ON_PLATFORM) == 0 {
            return;
        }
        let d5 = g.ram.i32(a1 + Y).wrapping_add(box_top);
        set_y(g, d5);
        let v = g.ram.i32(a1 + VY).wrapping_add(0x2800);
        set_vy(g, v);
        g.ram.set_u8(JUMP_HOLD_COUNTER, 0);
        g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 0);
        let f = g.ram.u8(FLOOR_CONTACT) | 0xC7;
        g.ram.set_u8(FLOOR_CONTACT, f);
        g.ram.bset(a1 + PLATFORM_FLAGS, 0);
        return;
    }
    platform_probe(g, a1, &mut d3, 1, 0, -8);
    platform_probe(g, a1, &mut d3, 2, 0, 8);
    let s = state(g);
    if s == 0x0D || s == 0x0E || s <= 2 {
        platform_probe(g, a1, &mut d3, 6, 0, 3);
        platform_probe(g, a1, &mut d3, 7, 0, -3);
    }
    if g.ram.u8(ON_PLATFORM) != 0 {
        // loc_00C1A4: land on top if coming from above
        let d0 = (y(g).wrapping_sub(vy(g))) as u32;
        let d5 = g.ram.i32(a1 + Y).wrapping_add(box_top);
        let d2 = (d5.wrapping_sub(g.ram.i32(a1 + VY))) as u32;
        let lands = if g.ram.btst(a1 + PLATFORM_FLAGS, 3) {
            // loc_00C208
            d0 <= d2
                || (g.ram.i16(P + VY) >= 0
                    && (y(g).wrapping_sub(0x2_0000) as u32) < d5 as u32)
        } else {
            d0 <= d2
        };
        if lands {
            // loc_00C1DA
            set_y(g, d5);
            let v = g.ram.i32(a1 + VY).wrapping_add(0x2800);
            set_vy(g, v);
            g.ram.set_u8(JUMP_HOLD_COUNTER, 0);
            g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 0);
            let carry = g.ram.i32(a1 + VX);
            set_x(g, x(g).wrapping_add(carry));
            let f = g.ram.u8(FLOOR_CONTACT) | d3;
            g.ram.set_u8(FLOOR_CONTACT, f);
            g.ram.bset(a1 + PLATFORM_FLAGS, 0);
            return;
        }
        g.ram.set_u8(ON_PLATFORM, 0);
    }
    // loc_00C236
    if g.ram.btst(a1 + PLATFORM_FLAGS, 1) {
        return;
    }
    if point_in_body(g, a1, -32, -8) || point_in_body(g, a1, -32, 8) {
        // loc_00C254: head against its underside
        let d0 = (y(g).wrapping_sub(0x20_0000).wrapping_sub(vy(g))) as u32;
        let rom = g.rom();
        let sum = rom.u8(e).wrapping_add(rom.u8(e + 1)) as i8 as i32;
        let d5 = g.ram.i32(a1 + Y).wrapping_add(sum << 16);
        let d2 = (d5.wrapping_sub(g.ram.i32(a1 + VY))) as u32;
        if d2 < d0 {
            set_y(g, y(g).wrapping_sub(vy(g)));
            set_vy(g, 0);
            g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 7);
            return;
        }
    }
    // loc_00C296: sides
    for dy in [-2, -16, -32] {
        if point_in_body(g, a1, dy, -8) {
            // sub_00C2E4
            let v = vx(g);
            if v < 0 {
                set_x(g, x(g).wrapping_sub(v));
            }
            let pv = g.ram.i32(a1 + VX);
            if pv >= 0 {
                set_x(g, x(g).wrapping_add(pv));
            }
            set_vx(g, 0);
        }
    }
    for dy in [-2, -16, -32] {
        if point_in_body(g, a1, dy, 8) {
            // sub_00C2C2
            let v = vx(g);
            if v >= 0 {
                set_x(g, x(g).wrapping_sub(v));
            }
            let pv = g.ram.i32(a1 + VX);
            if pv < 0 {
                set_x(g, x(g).wrapping_add(pv));
            }
            set_vx(g, 0);
        }
    }
}

// ================================================================ movement

/// ApplyGravity ($00BB2A). Returns the new vy (d0).
fn apply_gravity(g: &mut Game) -> i32 {
    let mut d0 = vy(g);
    if d0 < 0 {
        d0 = d0.wrapping_add(0x2A80);
    } else {
        if !g.ram.btst(PLAYER_PHYSICS_FLAGS, 3) {
            d0 = d0.wrapping_add(0x12C0);
        }
        d0 = d0.wrapping_add(0x1540);
    }
    if d0 >= 0x6_0000 {
        d0 = 0x6_0000;
    }
    set_vy(g, d0);
    d0
}

/// sub_00B52E.
fn clear_vx_unless_kept(g: &mut Game) {
    if g.ram.u8(KEEP_VX) == 0 {
        set_vx(g, 0);
    }
}

/// ApplyGroundFriction ($00B53A).
fn apply_ground_friction(g: &mut Game) {
    let v = vx(g);
    let m = mag(v);
    if m <= 0x1000 {
        set_vx(g, 0);
        return;
    }
    let mut d0 = m - 0x1000;
    if d0 >= 0x1_6000 {
        d0 = 0x1_6000;
    }
    set_vx(g, if vx(g) < 0 { (d0 as i32).wrapping_neg() } else { d0 as i32 });
}

/// PlayerGroundMove ($00C8E8) and its table tbl_00C90C.
fn player_ground_move(g: &mut Game) {
    let overspeed = mag(vx(g)) > 0x1_8000;
    let dir = held(g) & 0xF;
    match dir {
        2 => {
            // sub_00C92C: Down: crouch
            apply_ground_friction(g);
            let s = state(g);
            if s & 1 != 0 {
                if s != 0x0F {
                    set_anim_state(g, 0x0F, 24); // loc_00CB1E
                }
            } else if s != 0x10 {
                set_anim_state(g, 0x10, 26); // loc_00CB2A
            }
        }
        4..=6 => {
            // sub_00C9A6: Left
            set_state(g, 4);
            set_vx(g, vx(g).wrapping_sub(0x2000));
            walk(g, overspeed, true, 6);
        }
        8..=10 => {
            // sub_00C9BA: Right
            set_state(g, 3);
            set_vx(g, vx(g).wrapping_add(0x2000));
            walk(g, overspeed, true, 4);
        }
        _ => {
            // sub_00C94E: no direction
            let s = state(g);
            if s == 0x11 || s == 0x12 {
                // loc_00C980
                let v = vx(g);
                if v == 0 {
                    return;
                }
                let m = mag(v);
                if m < 0x1800 {
                    set_vx(g, 0);
                    return;
                }
                let d1 = m - 0x1800;
                let neg = g.ram.i16(P + VX) < 0;
                set_vx(g, if neg { (d1 as i32).wrapping_neg() } else { d1 as i32 });
                return;
            }
            let d0 = g.ram.u8(P + ANIM);
            if vx(g) != 0 {
                walk(g, overspeed, false, d0);
                return;
            }
            if d0 == 0x14 || d0 == 0x16 || d0 <= 2 {
                return;
            }
            stand_facing(g, d0);
        }
    }
}

/// loc_00C9CC: walking animation (d0) and speed cap.
fn walk(g: &mut Game, overspeed: bool, pushing: bool, mut d0: u8) {
    let v = vx(g);
    let mut d2 = if v < 0 { 2u8 } else { 0 };
    let m = mag(v);
    let mut d1 = m.wrapping_sub(0x1000);
    g.d1 = d1;
    if (d1 as i32) <= 0 && !pushing {
        // loc_00CA3E
        set_vx(g, 0);
        stand_facing(g, d0);
        return;
    }
    if g.ram.u8(KEEP_VX) == 0 {
        d2 ^= d0;
        if d2 & 2 != 0 || d1 < 0x8000 {
            // loc_00C9FA: turning or slow: the turn/start animation
            let was = d0;
            d0 = if was & 2 != 0 { 18 } else { 16 };
        }
    }
    if d0 != g.ram.u8(P + ANIM) {
        player_set_anim(g, P, d0);
        return;
    }
    if overspeed {
        d1 = d1.wrapping_sub(0x2000);
        if d1 < 0x1_6000 {
            d1 = 0x1_6000;
        }
    } else if d1 >= 0x1_6000 {
        d1 = 0x1_6000;
    }
    let neg = g.ram.i16(P + VX) < 0;
    set_vx(g, if neg { (d1 as i32).wrapping_neg() } else { d1 as i32 });
}

/// loc_00CA42: standing, facing by bit 1 of the animation number.
fn stand_facing(g: &mut Game, d0: u8) {
    if d0 & 2 == 0 {
        set_anim_state(g, 1, 0); // sub_00CAA6
    } else {
        set_anim_state(g, 2, 2); // loc_00CAB2
    }
}

/// PlayerJumpStart ($00C834).
fn player_jump_start(g: &mut Game) {
    if input_word(g) & 0x20 == 0 {
        return;
    }
    if g.ram.bset(PLAYER_PHYSICS_FLAGS, 0) {
        return;
    }
    g.play_sound(0xA2);
    let mut d1 = vy(g) as u32;
    set_vy(g, 0xFFFC_E000u32 as i32);
    let d0 = state(g);
    if d0 >= 0x1D {
        // loc_00C882: from a slide, the fall speed becomes vx
        if d1 >= 0x4_0000 {
            d1 = 0x4_0000;
        }
        if d0 & 1 == 0 {
            d1 = d1.wrapping_neg();
        }
        set_vx(g, d1 as i32);
    } else if d0 < 3 || d0 >= 5 {
        if d0 & 1 != 0 {
            set_anim_state(g, 5, 12); // loc_00CAD6
        } else {
            set_anim_state(g, 6, 14); // loc_00CAE2
        }
        return;
    }
    // loc_00C89C
    if d0 & 1 != 0 {
        set_anim_state(g, 7, 8);
    } else {
        set_anim_state(g, 8, 10);
    }
}

/// PlayerJumpHold ($00C8A8).
fn player_jump_hold(g: &mut Game) {
    let w = input_word(g);
    g.d1_word(w);
    if !g.ram.btst(PLAYER_PHYSICS_FLAGS, 2) && w & 0x2000 != 0 {
        let c = g.ram.u8(JUMP_HOLD_COUNTER).wrapping_add(1);
        g.ram.set_u8(JUMP_HOLD_COUNTER, c);
        if c < 0x14 {
            set_vy(g, 0xFFFC_E000u32 as i32);
        }
        if c <= 0x26 {
            if c == 0x26 {
                g.ram.bset(PLAYER_PHYSICS_FLAGS, 3);
            }
            return;
        }
    }
    let f = physics_flags(g) | 7;
    g.ram.set_u8(PLAYER_PHYSICS_FLAGS, f);
}

/// PlayerAirMove ($00C718).
fn player_air_move(g: &mut Game) {
    let overspeed = mag(vx(g)) > 0x1_A000;
    let d1 = input_word(g);
    g.d1_word(d1);
    if d1 & 0x0800 != 0 {
        set_vx(g, vx(g).wrapping_add(0x1000));
        if !state_odd(g) {
            set_state(g, state(g).wrapping_sub(1));
        }
        if g.ram.btst(P + ANIM, 1) {
            let a = g.ram.u8(P + ANIM) ^ 2;
            g.ram.set_u8(P + ANIM, a);
        }
    }
    if d1 & 0x0400 != 0 {
        set_vx(g, vx(g).wrapping_sub(0x1000));
        if state_odd(g) {
            set_state(g, state(g).wrapping_add(1));
        }
        if !g.ram.btst(P + ANIM, 1) {
            let a = g.ram.u8(P + ANIM) ^ 2;
            g.ram.set_u8(P + ANIM, a);
        }
    }
    let m = mag(vx(g));
    if m <= 0x800 {
        set_vx(g, 0);
    } else {
        let mut d0 = m - 0x800;
        if overspeed {
            d0 = d0.wrapping_sub(0x1000);
            if d0 < 0x1_A000 {
                d0 = 0x1_A000;
            } else if d0 >= 0x4_0000 {
                d0 = 0x4_0000;
            }
        } else if d0 >= 0x1_A000 {
            d0 = 0x1_A000;
        }
        set_vx(g, if vx(g) < 0 { (d0 as i32).wrapping_neg() } else { d0 as i32 });
    }
    // loc_00C7CE: Down or a jump press in the air: bounce stance
    if state(g) >= 0x17 {
        return;
    }
    if d1 & 0x0200 == 0 && d1 & 0x0020 == 0 {
        return;
    }
    g.ram.bclr(PLAYER_PHYSICS_FLAGS, 3);
    if state(g) >= 0x13 {
        return;
    }
    g.ram.bclr(P + STATUS, 1);
    g.ram.set_u8(BOUNCE_ARMED, 1);
    if state_odd(g) {
        set_state(g, 0x13);
        g.ram.set_u8(P + ANIM, 0x1C);
    } else {
        set_state(g, 0x14);
        g.ram.set_u8(P + ANIM, 0x1E);
    }
    g.ram.set_u8(P + FRAME, if vy(g) < 0 { 0 } else { 1 });
}

/// sub_00BA0A: ground physics.
fn ground_physics(g: &mut Game) {
    player_ground_move(g);
    player_jump_start(g);
    apply_gravity(g);
    player_move_and_collide(g);
    platforms(g);
    leave_ground(g);
}

/// sub_00BA22: no steering (throwing on the ground).
fn stand_physics(g: &mut Game) {
    clear_vx_unless_kept(g);
    apply_ground_friction(g);
    player_jump_start(g);
    apply_gravity(g);
    player_move_and_collide(g);
    platforms(g);
    leave_ground(g);
}

/// sub_00BA3E: air physics.
fn air_physics(g: &mut Game) {
    g.ram.set_u8(SPIKE_BOUNCE, 0);
    player_air_move(g);
    player_jump_hold(g);
    apply_gravity(g);
    player_move_and_collide(g);
    platforms(g);
    air_landing(g);
}

/// sub_00BA5C: sliding.
fn slide_physics(g: &mut Game) {
    slide_steer(g);
    player_jump_start(g);
    apply_gravity(g);
    let w = g.ram.u16(P + VY);
    g.ram.set_u16(SAVED_VY, w);
    player_move_and_collide(g);
    platforms(g);
    slide_end(g);
    leave_ground(g);
}

/// sub_00C62A: on a slide, pressing the facing direction drops at full
/// speed; vy never points up.
fn slide_steer(g: &mut Game) {
    let d1 = input_word(g);
    if d1 & 0x0800 != 0 {
        if state_odd(g) {
            set_vy(g, 0x6_0000);
        }
    } else if d1 & 0x0400 != 0 && !state_odd(g) {
        set_vy(g, 0x6_0000);
    }
    if g.ram.i16(P + VY) < 0 {
        set_vy(g, 0);
    }
}

/// sub_00BA7C: off the slide: walk on with the slide speed.
fn slide_end(g: &mut Game) {
    if physics_flags(g) != 0 || g.ram.u8(SLOPE_CONTACT) != 0 {
        return;
    }
    let d0 = g.ram.u16(SAVED_VY);
    if state_odd(g) {
        g.ram.set_u16(P + VX, d0);
        set_anim_state(g, 3, 4); // loc_00CABE
    } else {
        g.ram.set_u16(P + VX, d0.wrapping_neg());
        set_anim_state(g, 4, 6); // loc_00CACA
    }
}

/// loc_00B95A: no floor under a grounded player: start falling.
fn leave_ground(g: &mut Game) {
    if g.ram.u8(FLOOR_CONTACT) != 0 || physics_flags(g) != 0 {
        return;
    }
    g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 7);
    let d1 = state(g);
    g.d1_byte(d1);
    if g.ram.bclr(PLAYER_SPRUNG, 0) || g.ram.bclr(SPIKE_BOUNCE, 0) {
        // loc_00B9F0
        if state_odd(g) {
            set_anim_state(g, 7, 8);
        } else {
            set_anim_state(g, 8, 10);
        }
        return;
    }
    if d1 >= 0x1D {
        // loc_00B9CA: off a slide: the fall speed becomes vx
        let mut v = vy(g);
        if state_odd(g) {
            set_anim_state(g, 7, 8);
        } else {
            v = v.wrapping_neg();
            set_anim_state(g, 8, 10);
        }
        g.d1 = v as u32;
        set_vx(g, v);
        g.ram.set_u8(P + FRAME, 0x0A);
        anim_fall_frame(g);
        return;
    }
    if d1 < 0x0F {
        set_state(g, d1.wrapping_add(8));
        return;
    }
    let odd = d1 & 1 != 0;
    if vx(g) != 0 {
        if odd {
            set_state(g, 0x0B);
            player_set_anim(g, P, 4);
        } else {
            set_state(g, 0x0C);
            player_set_anim(g, P, 6);
        }
    } else if odd {
        set_state(g, 9);
        player_set_anim(g, P, 0);
    } else {
        set_state(g, 0x0A);
        player_set_anim(g, P, 2);
    }
}

/// loc_00C3C2: landing at the end of air physics.
fn air_landing(g: &mut Game) {
    if !g.ram.btst(FLOOR_CONTACT, 0) && g.ram.u8(SLOPE_CONTACT) != 0 {
        return;
    }
    if physics_flags(g) != 0 {
        return;
    }
    g.ram.set_u16(RAM_F314, 0x14);
    let d2 = state(g);
    let d1 = held(g);
    g.d1_byte(d1);
    if d1 & 8 != 0 {
        set_anim_state(g, 3, 4);
        return;
    }
    if d1 & 4 != 0 {
        set_anim_state(g, 4, 6);
        return;
    }
    if d1 & 2 != 0 {
        if d2 & 1 != 0 {
            set_anim_state(g, 0x0F, 24);
        } else {
            set_anim_state(g, 0x10, 26);
        }
        return;
    }
    let anim = match d2 {
        0x13 => Some(8),
        0x14 => Some(10),
        0x17 => Some(12),
        0x18 => Some(14),
        _ => None,
    };
    if let Some(a) = anim {
        g.ram.set_u8(P + ANIM, a);
    }
    set_state(g, if d2 & 1 != 0 { 0x11 } else { 0x12 });
}

/// sub_00BAA8: states $0D/$0E (edge balance).
fn sub_00baa8(g: &mut Game) {
    let d1 = state(g);
    if d1 != 0x0D && d1 != 0x0E {
        return;
    }
    let d3 = g.ram.u8(FLOOR_CONTACT);
    if d3 & 0x40 != 0 && d3 & 0x80 != 0 {
        if d1 & 1 == 0 {
            set_anim_state(g, 2, 2);
        } else {
            set_anim_state(g, 1, 0);
        }
        return;
    }
    if d3 & 2 != 0 {
        if d1 != 0x0D {
            set_anim_state(g, 0x0D, 20); // sub_00CB06
        }
    } else if d1 != 0x0E {
        set_anim_state(g, 0x0E, 22); // sub_00CB12
    }
}

/// sub_00BAF0: standing near an edge for two frames: edge balance.
fn edge_check(g: &mut Game) {
    let d3 = g.ram.u8(FLOOR_CONTACT);
    if !(d3 & 0x40 != 0 && d3 & 0x80 != 0) && physics_flags(g) == 0 {
        if !g.ram.bset(RAM_F312, 0) {
            return;
        }
        if d3 & 2 != 0 {
            set_anim_state(g, 0x0D, 20);
        } else if d3 & 4 != 0 {
            set_anim_state(g, 0x0E, 22);
        }
    }
    g.ram.set_u16(RAM_F312, 0);
}

// ================================================================ swimming

/// sub_00BB60: sink, at most $14000.
fn swim_gravity(g: &mut Game) {
    let mut d0 = vy(g).wrapping_add(0x1000);
    if d0 >= 0x1_4000 {
        d0 = 0x1_4000;
    }
    set_vy(g, d0);
}

/// PlayerSwimMove ($00B9FE).
fn player_swim_move(g: &mut Game) {
    swim_steer(g);
    swim_gravity(g);
    swim_collide(g);
}

/// sub_00C666.
fn swim_steer(g: &mut Game) {
    let d1 = input_word(g);
    let d0;
    if d1 & 0x0800 != 0 {
        set_vx(g, vx(g).wrapping_add(0x1000));
        if !state_odd(g) {
            set_state(g, state(g).wrapping_sub(1));
        }
        if g.ram.btst(P + ANIM, 1) {
            let a = g.ram.u8(P + ANIM) ^ 2;
            g.ram.set_u8(P + ANIM, a);
        }
        d0 = mag(vx(g));
    } else if d1 & 0x0400 != 0 {
        set_vx(g, vx(g).wrapping_sub(0x1000));
        if state_odd(g) {
            set_state(g, state(g).wrapping_add(1));
        }
        if !g.ram.btst(P + ANIM, 1) {
            let a = g.ram.u8(P + ANIM) ^ 2;
            g.ram.set_u8(P + ANIM, a);
        }
        d0 = mag(vx(g));
    } else {
        let m = mag(vx(g));
        if m <= 0x400 {
            set_vx(g, 0);
            d0 = u32::MAX; // marker: skip the cap
        } else {
            d0 = m - 0x400;
        }
    }
    if d0 != u32::MAX {
        let c = d0.min(0x1_8000);
        set_vx(g, if vx(g) < 0 { (c as i32).wrapping_neg() } else { c as i32 });
    }
    if d1 & 0x2000 == 0 {
        g.ram.set_u8(SWIM_JUMP_COUNTER, 0);
        return;
    }
    let c = g.ram.u8(SWIM_JUMP_COUNTER);
    if c < 0x14 {
        g.ram.set_u8(SWIM_JUMP_COUNTER, c + 1);
        set_vy(g, 0xFFFE_0000u32 as i32);
    }
}

/// loc_00BB7E: movement in water; only types 9-12 are passable.
fn swim_collide(g: &mut Game) {
    g.ram.set_u8(FLOOR_CONTACT, 0);
    set_y(g, y(g).wrapping_add(vy(g)));
    probe_floor(g, 0, 0, -20);
    probe_floor(g, 1, 0, 20);
    probe_floor(g, 2, 0, -3);
    probe_floor(g, 3, 0, 3);
    let water = |t: u8| (9..=12).contains(&t);
    for dx in [-20, 20] {
        // sub_00BC30
        let t = collision_type(g, P, -32, dx);
        if !water(t) {
            let v = vy(g);
            if v < 0 {
                set_y(g, y(g).wrapping_sub(v));
                set_vy(g, 0);
            }
        }
    }
    set_x(g, x(g).wrapping_add(vx(g)));
    for dy in [-2, -32] {
        // sub_00BC80
        let t = collision_type(g, P, dy, -20);
        if !water(t) {
            let v = ((x(g).wrapping_add(0xC_0000)) as u32 & 0xFFF0_0000).wrapping_add(0x4_0000);
            set_x(g, v as i32);
            set_vx(g, 0);
        }
    }
    for dy in [-2, -32] {
        // sub_00BC50
        let t = collision_type(g, P, dy, 20);
        if !water(t) {
            let v = ((x(g).wrapping_sub(0xC_0000)) as u32 & 0xFFF0_0000).wrapping_add(0xB_0000);
            set_x(g, v as i32);
            set_vx(g, 0);
        }
    }
    // current: types 11/12 push by $600
    let t = collision_type(g, P, -16, 0);
    let mut d0 = vx(g);
    let negate = match t {
        12 => {
            d0 = d0.wrapping_add(0x600);
            false
        }
        11 => {
            d0 = d0.wrapping_sub(0x600).wrapping_neg();
            true
        }
        _ => return,
    };
    if d0 <= 0xFFFF_4000u32 as i32 {
        d0 = 0xFFFF_4000u32 as i32;
    }
    set_vx(g, if negate { d0.wrapping_neg() } else { d0 });
}

/// sub_00B66A: a bubble (object $93, subtype 7) every 32 frames of the
/// random seed's top byte.
fn swim_bubbles(g: &mut Game) {
    if g.ram.u8(RANDOM_SEED) & 0x1F != 0 {
        return;
    }
    let mut a1 = OBJECT_SLOTS_B + 0x140;
    for _ in 0..9 {
        if g.ram.u16(a1) == 0 {
            g.ram.set_u16(a1, 0x93);
            g.ram.set_u8(a1 + SUBTYPE, 7);
            g.ram.set_u16(a1 + X, xw(g));
            g.ram.set_u16(a1 + Y, yw(g).wrapping_sub(0x10));
            return;
        }
        a1 += 0x40;
    }
}

/// sub_00B59A: start a scripted route (ROUTE_INDEX nonzero).
fn route_start(g: &mut Game) {
    let d0 = g.ram.u8(ROUTE_INDEX);
    if d0 == 0 {
        return;
    }
    let script = g.rom().u16(0x00B5DC + 2 * d0 as u32);
    g.ram.set_u16(P + SCRIPT, script);
    g.ram.set_u16(P + COUNTER, 0);
    set_vy(g, 0);
    set_vx(g, 0);
    g.ram.set_u16(ROUTE_Y, yw(g));
    g.ram.set_u16(ROUTE_X, xw(g));
    set_state(g, 0x29);
    g.play_sound(0xB4);
    player_set_anim(g, P, 72);
}

/// sub_00B2A2: follow the route: (frames, y, x) word triples, -1 ends.
fn route_follow(g: &mut Game) {
    if g.ram.u16(P + COUNTER) == 0 {
        let a1 = g.ram.u16(P + SCRIPT) as u32;
        let (d0, d1, d2) = (g.read_u16(a1) as i16, g.read_u16(a1 + 2) as i16, g.read_u16(a1 + 4) as i16);
        g.ram.set_u16(P + SCRIPT, (a1 + 6) as u16);
        if d0 < 0 {
            // loc_00B2FA
            g.ram.set_u8(IN_WATER, 0);
            g.ram.set_u8(WATER_ENTERED, 0);
            g.ram.set_u8(ROUTE_INDEX, 0);
            g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 7);
            g.play_sound(0xB1);
            set_anim_state(g, 7, 8);
            anim_refresh(g, P);
            return;
        }
        let d3 = g.ram.u16(ROUTE_Y);
        let d4 = g.ram.u16(ROUTE_X);
        g.ram.set_u16(P + Y, d3);
        g.ram.set_u16(P + X, d4);
        g.ram.set_u16(ROUTE_Y, d1 as u16);
        g.ram.set_u16(ROUTE_X, d2 as u16);
        g.ram.set_u16(P + COUNTER, d0 as u16);
        if d0 == 0 {
            g.untranslated("divs.w by zero at $00B2E0");
            return;
        }
        let q = |n: i16, m: u16| -> u16 {
            let num = n.wrapping_sub(m as i16) as i32;
            let r = num / d0 as i32;
            if r < i16::MIN as i32 || r > i16::MAX as i32 { num as u16 } else { r as u16 }
        };
        g.ram.set_u16(P + VY, q(d1, d3));
        g.ram.set_u16(P + VX, q(d2, d4));
    }
    let c = g.ram.u16(P + COUNTER).wrapping_sub(1);
    g.ram.set_u16(P + COUNTER, c);
    obj_apply_velocity(g, P);
    anim_step(g, P);
}

/// ObjApplyVelocity ($001CD2).
pub fn obj_apply_velocity(g: &mut Game, a0: u16) {
    let x = g.ram.i32(a0 + X).wrapping_add(g.ram.i32(a0 + VX));
    g.ram.set_i32(a0 + X, x);
    let y = g.ram.i32(a0 + Y).wrapping_add(g.ram.i32(a0 + VY));
    g.ram.set_i32(a0 + Y, y);
}

// ================================================================ special states

/// sub_00B192: state $1F, try lost.
fn try_lost(g: &mut Game) {
    let t = g.ram.u16(TRY_LOST_TIMER).wrapping_sub(1);
    g.ram.set_u16(TRY_LOST_TIMER, t);
    if t == 0 {
        try_over(g);
        return;
    }
    g.ram.set_u16(P + X, xw(g).wrapping_sub(2));
    g.ram.set_u16(P + Y, yw(g).wrapping_sub(2));
    g.ram.bclr(P + FLAGS, 2);
    anim_step(g, P);
}

/// loc_00B1AA.
fn try_over(g: &mut Game) {
    if g.ram.u16(PLAYER_TRIES) == 0 {
        g.ram.set_u8(NO_TRIES_LEFT, 1);
    }
    g.ram.set_u16(FADE_REQUEST, 0xFFFF);
    g.ram.set_u8(RAM_F40F, 1);
}

/// sub_00B1C4: states $21/$22, falling into a pit.
fn fall_death(g: &mut Game) {
    let c = g.ram.u16(P + COUNTER).wrapping_sub(1);
    g.ram.set_u16(P + COUNTER, c);
    if c == 0 {
        try_over(g);
        return;
    }
    if c == 0x1E {
        let a = g.ram.u8(P + ANIM).wrapping_add(4);
        player_set_anim(g, P, a);
    }
    let d0 = apply_gravity(g);
    set_y(g, y(g).wrapping_add(d0));
    anim_step(g, P);
}

/// sub_00B1E8: states $23/$24, hurt.
fn hurt(g: &mut Game) {
    let c = g.ram.u8(P + COUNTER).wrapping_sub(1);
    g.ram.set_u8(P + COUNTER, c);
    if c == 0 {
        g.ram.set_u8(HIT_STUN, 0);
        set_anim_state(g, 1, 0);
    }
    anim_step(g, P);
}

/// sub_00B1FA: states $25/$26, hanging from an object.
fn hanging(g: &mut Game) {
    g.ram.set_u8(BOUNCE_ARMED, 1);
    if !g.ram.btst(PLAYER_INPUT_PRESSED, 5) {
        let a1 = g.ram.u32(HANG_OBJECT);
        let f = |g: &mut Game, o: u16| g.read_u16(a1.wrapping_add(o as u32));
        let ny = f(g, Y).wrapping_add(f(g, HANG_DY));
        g.ram.set_u16(P + Y, ny);
        let nx = f(g, X).wrapping_add(f(g, HANG_DX));
        g.ram.set_u16(P + X, nx);
        hang_pose(g);
        return;
    }
    // loc_00B228: jump off
    if g.ram.u16(CURRENT_LEVEL) == 3 {
        load_palette(g, 0x06956A);
    }
    g.ram.set_u8(PLAYER_PHYSICS_FLAGS, 7);
    g.ram.set_u16(PLAYER_INPUT, 0);
    g.ram.set_u8(PLAYER_HANGING, 0);
    set_vx(g, 0x3_0000);
    match g.ram.u8(P + FRAME) {
        0 => {
            set_vx(g, 0);
            set_vy(g, 0);
        }
        1 => set_vy(g, 0xFFFF_0000u32 as i32),
        _ => set_vy(g, 0xFFFD_8000u32 as i32),
    }
    if state_odd(g) {
        set_anim_state(g, 7, 8);
    } else {
        set_vx(g, vx(g).wrapping_neg());
        set_anim_state(g, 8, 10);
    }
    air_physics(g);
    fall_throw_check(g);
    anim_fall(g);
}

/// sub_00B322: states $2B/$2C, crushed.
fn crushed(g: &mut Game) {
    if g.ram.u16(P + COUNTER) == 0 {
        g.ram.bset(P + FLAGS, 2);
        let s = g.ram.u8(P + STEP).wrapping_sub(1);
        g.ram.set_u8(P + STEP, s);
        if s == 0 {
            g.ram.bclr(P + FLAGS, 2);
            let c = g.ram.u16(P + COUNTER).wrapping_add(1);
            g.ram.set_u16(P + COUNTER, c);
            g.ram.set_u8(P + STEP, 0x10);
            player_set_anim(g, P, 6);
            anim_refresh(g, P);
            return;
        }
        let dy: u16 = if g.ram.u8(RAM_F452) == 1 { 4 } else { 0xFFFC };
        g.ram.set_u16(P + Y, yw(g).wrapping_add(dy));
    } else {
        let s = g.ram.u8(P + STEP).wrapping_sub(1);
        g.ram.set_u8(P + STEP, s);
        if s != 0 {
            g.ram.set_u16(P + X, xw(g).wrapping_sub(2));
        } else {
            g.ram.set_u16(P + VX, 0xFFFF);
            set_state(g, 4);
            g.ram.set_u8(RAM_F452, 0);
            g.ram.set_u8(PLAYER_DYING, 0);
        }
    }
    anim_step(g, P);
}

/// sub_00B386: states $2D/$2E.
fn sub_00b386(g: &mut Game) {
    let d0 = g.ram.u16(ROUND_SCRATCH + 0x10);
    if (d0.wrapping_sub(0x1C) as i16) < 0 {
        g.ram.set_u8(PLAYER_DYING, 0);
        g.ram.set_u8(RAM_9864, 0);
        set_anim_state(g, 1, 0);
    } else {
        let mut d0 = d0.wrapping_sub(0x28);
        if (d0 as i16) < 0 {
            d0 = 0;
        }
        g.ram.set_u16(P + Y, 0xD0u16.wrapping_sub(d0));
        let half = g.ram.u16(ROUND_SCRATCH + 8) >> 1;
        let mut d1 = xw(g).wrapping_sub(half);
        if d1 < 0x28 {
            d1 = 40;
        }
        g.ram.set_u16(P + X, d1);
    }
    anim_step(g, P);
}

/// sub_00B3CC: state $2F.
fn sub_00b3cc(g: &mut Game) {
    apply_gravity(g);
    obj_apply_velocity(g, P);
    if yw(g) < 0x1D0 {
        return;
    }
    set_y(g, 0x1D0_0000);
    set_vx(g, 0);
    set_vy(g, 0);
    set_state(g, state(g).wrapping_add(1));
    g.ram.set_u16(P + COUNTER, 0x14);
    g.ram.set_u8(P + FRAME, 4);
    anim_refresh(g, P);
}

/// sub_00B404: state $30.
fn sub_00b404(g: &mut Game) {
    let c = g.ram.u16(P + COUNTER);
    if c != 0 {
        g.ram.set_u16(P + COUNTER, c - 1);
        if c == 1 {
            loc_00b438(g);
        }
        return;
    }
    if xw(g) == 0xF0 {
        g.ram.set_u16(P + X + 2, 0);
        set_vx(g, 0);
        g.ram.set_u8(0xF420, 1);
        // sub_001D0A: ObjNextStateSetAnim with animation 0
        set_state(g, state(g).wrapping_add(1));
        player_set_anim(g, P, 0);
    }
    obj_apply_velocity(g, P);
    anim_step(g, P);
}

/// loc_00B438: walk towards x = $F0 (ObjSetAnim, $001CE8, is the same
/// code as PlayerSetAnim).
fn loc_00b438(g: &mut Game) {
    let x = xw(g);
    if x == 0xF0 {
        return;
    }
    if x < 0xF0 {
        g.ram.set_u16(P + VX, 1);
        player_set_anim(g, P, 4); // sub_001D2E
    } else {
        g.ram.set_u16(P + VX, 0xFFFF);
        player_set_anim(g, P, 6); // sub_001D32
    }
    anim_refresh(g, P);
}

/// LoadPalette ($00CF3E): a sparse palette list into PaletteBuffer
/// ($FFF780). Each word is a colour (bits 1-3, 5-7, 9-11) whose other
/// bits give the entry: bits 12-15 the colour index, bit 4 and bit 8
/// the palette line; bit 0 ends the list.
fn load_palette(g: &mut Game, mut a1: u32) {
    g.ram.set_u8(PALETTE_DIRTY, 1);
    loop {
        let w = g.read_u16(a1);
        a1 += 2;
        let index = (w & 0x10) | (w.rotate_left(4) & 0xF) | ((w & 0x100) >> 3);
        g.ram.set_u16(PALETTE_BUFFER.wrapping_add(index * 2), w & 0xEEE);
        if w & 1 != 0 {
            return;
        }
    }
}

/// sub_00B460: state $31.
fn sub_00b460(g: &mut Game) {
    if g.ram.u8(0xF420) != 0 {
        anim_step(g, P);
        return;
    }
    set_state(g, state(g).wrapping_add(1)); // sub_00CBDC
    player_set_anim(g, P, 76);
    g.ram.set_u16(P + COUNTER, 0xA0);
    anim_refresh(g, P);
}

/// sub_00B47C: state $32.
fn sub_00b47c(g: &mut Game) {
    let d0 = g.ram.u16(P + COUNTER);
    if d0 == 0 {
        return;
    }
    g.ram.set_u16(P + COUNTER, d0 - 1);
    if d0 == 0x40 {
        // loc_00CDCA: sparkle burst in ObjectSlotsB
        let a1 = OBJECT_SLOTS_B;
        g.ram.set_u16(a1 + X, 0xFC);
        g.ram.set_u16(a1 + Y, 0x1B8);
        g.ram.set_u16(a1 + COUNTER, 0x34);
        g.ram.set_u16(a1 + VY, 0xFFFB);
        g.ram.set_u16(a1, 0x6C);
        g.ram.set_u32(a1 + ANIM_TABLE, ITEM_ANIMS);
        g.ram.set_u16(a1 + ART, 0xA580);
        g.ram.set_u8(a1 + FLAGS, 0x80);
        player_set_anim(g, a1, 6);
        return;
    }
    anim_step(g, P);
}

// ================================================================ bounce

/// PlayerBounceState ($00B128): states $13/$14.
fn player_bounce_state(g: &mut Game) {
    g.ram.set_u8(BOUNCE_ARMED, 1);
    if g.ram.bclr(P + STATUS, 1) {
        set_vy(g, 0xFFFC_E000u32 as i32);
        if held(g) & 0x20 != 0 {
            set_vy(g, vy(g).wrapping_add(0xFFFD_0000u32 as i32));
        }
    }
    air_physics(g);
    bounce_throw_check(g);
    // loc_00C344
    let d1 = state(g);
    g.d1_byte(d1);
    let d2 = match d1 {
        0x13 | 0x14 => {
            let d2 = if vy(g) < 0 { 0 } else { 1 };
            g.d1_byte(g.ram.u8(P + FRAME));
            if g.ram.u8(P + FRAME) == d2 {
                return;
            }
            d2
        }
        0x11 | 0x12 => 4,
        _ => {
            anim_fall(g);
            return;
        }
    };
    g.ram.set_u8(P + FRAME, d2);
    anim_refresh(g, P);
}

// ================================================================ throwing

/// sub_00B8A6: throw an item if one is left, the animation allows it
/// and one of the first five ObjectSlotsB slots is free.
fn try_throw(g: &mut Game) -> bool {
    if g.ram.u8(P + ANIM) >= 0x20 || g.ram.u16(THROW_ITEMS) == 0 {
        return false;
    }
    let mut a1 = OBJECT_SLOTS_B;
    for _ in 0..5 {
        if g.ram.u16(a1) == 0 {
            let n = g.ram.u16(THROW_ITEMS).wrapping_sub(1);
            g.ram.set_u16(THROW_ITEMS, n);
            hud_items(g);
            spawn_thrown_item(g, a1);
            return true;
        }
        a1 += 0x40;
    }
    false
}

/// loc_00CC48: thrown item (type 2) at an offset from the player that
/// depends on the animation (sub_00CC04).
fn spawn_thrown_item(g: &mut Game, a1: u16) {
    g.play_sound(0xA0);
    g.ram.set_u16(a1, 2);
    // sub_00CC04 / tbl_00CC38
    let idx = g.ram.u8(P + ANIM) >> 1;
    let off = g.rom().u8(0x00CC38 + idx as u32);
    let (mut d1, d2): (i32, u16) = match off {
        0x00 => (17, 16),
        0x06 => (20, 10),
        0x0C => (25, 24),
        0x12 => {
            g.ram.set_u16(a1 + COUNTER, 0x10);
            g.ram.set_u8(a1 + FLAGS, 4);
            (17, 16)
        }
        _ => {
            g.untranslated("sub_00CC04: unexpected table offset");
            return;
        }
    };
    g.d1 = d1 as u32;
    g.ram.set_u16(a1 + VX, 4);
    if !state_odd(g) {
        g.ram.set_u16(a1 + VX, 0xFFFC);
        d1 = (d1 as u16).wrapping_neg() as i32;
        g.d1_word(d1 as u16);
    }
    g.ram.set_u16(a1 + X, xw(g).wrapping_add(d1 as u16));
    g.ram.set_u16(a1 + Y, yw(g).wrapping_sub(d2));
    g.ram.set_u32(a1 + ANIM_TABLE, ITEM_ANIMS);
    g.ram.set_u16(a1 + ART, art_word(g, 0x92));
    let a = (g.ram.u16(RAM_F350) as u8).wrapping_mul(2);
    player_set_anim(g, a1, a);
}

/// sub_00B84C: Shot on the ground: standing throw.
fn throw_check(g: &mut Game) {
    if !pressed_shot(g) {
        return;
    }
    if physics_flags(g) != 0 {
        throw_moving(g);
        return;
    }
    if !try_throw(g) {
        return;
    }
    g.ram.set_u16(THROW_TIMER, 0x16);
    if state_odd(g) {
        set_anim_state(g, 0x15, 32); // loc_00CB36
    } else {
        set_anim_state(g, 0x16, 34); // loc_00CB42
    }
}

/// loc_00B874.
fn throw_moving(g: &mut Game) {
    if vx(g) != 0 {
        throw_fast(g);
    } else {
        throw_air(g);
    }
}

/// sub_00B824: Shot while crouching.
fn crouch_throw_check(g: &mut Game) {
    if !pressed_shot(g) {
        return;
    }
    if physics_flags(g) != 0 {
        throw_moving(g);
        return;
    }
    if !try_throw(g) {
        return;
    }
    g.ram.set_u16(THROW_TIMER, 0x0E);
    if state_odd(g) {
        set_anim_state(g, 0x1B, 44); // loc_00CB78
    } else {
        set_anim_state(g, 0x1C, 46); // loc_00CB82
    }
}

/// sub_00B87E.
fn air_throw_check(g: &mut Game) {
    if physics_flags(g) == 0 {
        throw_check(g);
        return;
    }
    if pressed_shot(g) {
        throw_air(g);
    }
}

/// loc_00B88E.
fn throw_air(g: &mut Game) {
    if !try_throw(g) {
        return;
    }
    g.ram.set_u16(THROW_TIMER, 0x0E);
    if state_odd(g) {
        set_anim_state(g, 0x17, 36); // loc_00CB4E
    } else {
        set_anim_state(g, 0x18, 38); // loc_00CB5A
    }
}

/// sub_00B948.
fn fall_throw_check(g: &mut Game) {
    if physics_flags(g) == 0 {
        throw_check(g);
        return;
    }
    if pressed_shot(g) {
        throw_fast(g);
    }
}

/// loc_00B91A.
fn throw_fast(g: &mut Game) {
    if !try_throw(g) {
        return;
    }
    g.ram.set_u16(THROW_TIMER, 0x0E);
    if state_odd(g) {
        set_anim_state(g, 0x19, 40); // sub_00CB64
    } else {
        set_anim_state(g, 0x1A, 42); // sub_00CB6E
    }
    if vy(g) >= 0xFFFE_0000u32 as i32 {
        g.ram.set_u8(P + FRAME, 2);
    }
}

/// sub_00B8D8: Shot in the bounce stance.
fn bounce_throw_check(g: &mut Game) {
    if physics_flags(g) == 0 || !pressed_shot(g) {
        return;
    }
    let s = state(g);
    if s == 0x11 || s == 0x12 {
        return;
    }
    if !try_throw(g) {
        return;
    }
    g.ram.set_u16(THROW_TIMER, 0x0E);
    if state_odd(g) {
        set_anim_state(g, 0x19, 40);
    } else {
        set_anim_state(g, 0x1A, 42);
    }
    g.ram.set_u8(P + FRAME, 2);
}

/// sub_00B7B8: when the throw timer runs out, back to the state the
/// throw interrupted.
fn throw_end(g: &mut Game) {
    if g.ram.u16(THROW_TIMER) != 0 {
        return;
    }
    let d1 = state(g);
    g.d1_byte(d1);
    let odd = d1 & 1 != 0;
    if d1 < 0x17 {
        if odd {
            set_anim_state(g, 1, 0);
        } else {
            set_anim_state(g, 2, 2);
        }
    } else if d1 < 0x19 {
        set_state(g, if odd { 5 } else { 6 });
        g.ram.set_u8(P + ANIM, if odd { 0x0C } else { 0x0E });
    } else if d1 < 0x1B {
        set_state(g, if odd { 7 } else { 8 });
        g.ram.set_u8(P + ANIM, if odd { 8 } else { 10 });
    } else if odd {
        set_anim_state(g, 0x0F, 24);
    } else {
        set_anim_state(g, 0x10, 26);
    }
}

// ================================================================ animation

/// PlayerSetAnim ($00CBE0): animation d0 from frame 0, timer and delay
/// from the animation's delay byte.
pub fn player_set_anim(g: &mut Game, a0: u16, d0: u8) {
    g.ram.set_u8(a0 + ANIM, d0);
    g.ram.set_u8(a0 + FRAME, 0);
    let a = anim_base(g, a0) + 1;
    let delay = g.read_u8(a);
    g.ram.set_u8(a0 + TIMER, delay);
    g.ram.set_u8(a0 + DELAY, delay);
}

/// `move.b #state,(3,a0)` + PlayerSetAnim (the $00CAA6-$00CBC8 setters).
fn set_anim_state(g: &mut Game, s: u8, anim: u8) {
    set_state(g, s);
    player_set_anim(g, P, anim);
}

/// Address of the current animation's record: table + table[anim].
fn anim_base(g: &mut Game, a0: u16) -> u32 {
    let table = g.ram.u32(a0 + ANIM_TABLE);
    let anim = g.ram.u8(a0 + ANIM) as u32;
    let off = g.read_u16(table + anim) as i16 as i32;
    table.wrapping_add(off as u32) & 0xFF_FFFF
}

/// sub_00C5DC: count the frame timer down; on expiry advance the frame
/// (wrapping at the frame count) and reload the timer. Refreshes the
/// sprite either way.
pub fn anim_step(g: &mut Game, a0: u16) {
    let rec = anim_base(g, a0);
    let count = g.read_u8(rec);
    let delay = g.read_u8(rec + 1);
    let t = g.ram.u8(a0 + TIMER).wrapping_sub(1);
    g.ram.set_u8(a0 + TIMER, t);
    if (t as i8) >= 0 {
        anim_refresh(g, a0);
        return;
    }
    g.ram.set_u8(a0 + TIMER, delay);
    let f = g.ram.u8(a0 + FRAME).wrapping_add(1);
    g.ram.set_u8(a0 + FRAME, f);
    if count > f {
        anim_refresh(g, a0);
        return;
    }
    g.ram.set_u8(a0 + FRAME, 0);
    anim_sprite(g, a0, rec + 2);
}

/// loc_00C55C: sprite for the current frame.
fn anim_refresh(g: &mut Game, a0: u16) {
    let rec = anim_base(g, a0);
    anim_sprite(g, a0, rec + 2);
}

/// loc_00C60A.
fn anim_sprite(g: &mut Game, a0: u16, frames: u32) {
    let f = g.ram.u8(a0 + FRAME) as u32;
    let w = g.read_u16(frames + 2 * f).wrapping_sub(2) & 0x7FFF;
    let s = g.read_u8(frames + 5 + w as u32);
    g.ram.set_u8(a0 + SPRITE, s);
    g.ram.set_u8(ANIM_CHANGED, 1);
}

/// The word compare at $00C4D6 / $00C522: d1's low byte is the frame,
/// bits 8-15 are left over.
fn frame_word_equals(g: &mut Game, d2: u16) -> bool {
    let f = g.ram.u8(P + FRAME);
    g.d1_byte(f);
    g.d1 as u16 == d2
}

/// loc_00C496: falling animation for states 7/8, others by state.
fn anim_fall(g: &mut Game) {
    let d1 = state(g);
    g.d1_byte(d1);
    if d1 == 7 || d1 == 8 {
        anim_fall_frame(g);
    } else if d1 >= 0x13 {
        anim_refresh(g, P);
    } else if d1 >= 0x11 {
        g.ram.set_u8(P + FRAME, 4);
        anim_refresh(g, P);
    } else {
        anim_step(g, P);
    }
}

/// loc_00C4A6: frame by vertical speed.
fn anim_fall_frame(g: &mut Game) {
    let v = vy(g);
    let d2 = if v >= 0 {
        let v = v as u32;
        if v < 0x2000 {
            1
        } else if v < 0x1_0000 {
            3
        } else {
            2
        }
    } else if (v.wrapping_neg() as u32) >= 0x2_0000 {
        0
    } else {
        1
    };
    if frame_word_equals(g, d2) {
        return;
    }
    g.ram.set_u8(P + FRAME, d2 as u8);
    anim_refresh(g, P);
}

/// loc_00C4FA: jumping animation for states 5/6, others by state.
fn anim_jump(g: &mut Game) {
    let d1 = state(g);
    g.d1_byte(d1);
    if d1 == 5 || d1 == 6 {
        anim_jump_frame(g);
    } else if d1 >= 0x17 {
        anim_step(g, P);
    } else if d1 >= 0x13 {
        anim_refresh(g, P);
    } else if d1 >= 0x11 {
        let f = if g.ram.u8(P + ANIM) >= 0x0C { 1 } else { 4 };
        g.ram.set_u8(P + FRAME, f);
        anim_refresh(g, P);
    } else {
        anim_step(g, P);
    }
}

/// loc_00C50A.
fn anim_jump_frame(g: &mut Game) {
    let d2 = if mag(vy(g)) >= 0x2_0000 { 0 } else { 2 };
    if frame_word_equals(g, d2) {
        return;
    }
    g.ram.set_u8(P + FRAME, d2 as u8);
    anim_refresh(g, P);
}

/// loc_00C476: states 9/10.
fn anim_c476(g: &mut Game) {
    if vy(g) < 0x3_0000 {
        anim_step(g, P);
        return;
    }
    set_state(g, state(g).wrapping_sub(4));
    let a = g.ram.u8(P + ANIM).wrapping_add(0x0C);
    g.ram.set_u8(P + ANIM, a);
    g.ram.set_u8(P + FRAME, 0);
    anim_refresh(g, P);
}

/// loc_00C43E: states $0B/$0C.
fn anim_c43e(g: &mut Game) {
    if vy(g) < 0x3_0000 {
        anim_step(g, P);
        return;
    }
    let a = g.ram.u8(P + ANIM);
    if a >= 0x10 {
        set_state(g, state(g).wrapping_sub(6));
        g.ram.set_u8(P + ANIM, a.wrapping_sub(4));
        g.ram.set_u8(P + FRAME, 0);
    } else {
        set_state(g, state(g).wrapping_sub(4));
        g.ram.set_u8(P + ANIM, a.wrapping_add(4));
        g.ram.set_u8(P + FRAME, 2);
    }
    anim_refresh(g, P);
}

/// loc_00C382: states $11/$12 end after RAM_F314 frames.
fn anim_c382(g: &mut Game) {
    let d1 = state(g);
    if d1 == 0x11 || d1 == 0x12 {
        let t = g.ram.u16(RAM_F314).wrapping_sub(1);
        g.ram.set_u16(RAM_F314, t);
        if (t as i16) >= 0 {
            return;
        }
        g.ram.set_u16(RAM_F314, 0);
        // sub_00C3A4
        let odd = d1 & 1 != 0;
        match (vx(g) == 0, odd) {
            (true, true) => set_anim_state(g, 1, 0),
            (true, false) => set_anim_state(g, 2, 2),
            (false, true) => set_anim_state(g, 3, 4),
            (false, false) => set_anim_state(g, 4, 6),
        }
    }
    anim_step(g, P);
}

/// loc_00C570: states $19/$1A.
fn anim_c570(g: &mut Game) {
    let d1 = state(g);
    g.d1_byte(d1);
    if d1 == 0x19 || d1 == 0x1A {
        anim_step(g, P);
        return;
    }
    if d1 == 0x0F || d1 == 0x10 {
        anim_refresh(g, P);
        return;
    }
    g.ram.set_u8(P + ANIM, if d1 & 1 != 0 { 8 } else { 0x0A });
    if d1 < 0x13 {
        g.ram.set_u8(P + FRAME, 0x0A);
        anim_fall_frame(g);
    } else {
        g.ram.set_u8(P + FRAME, 4);
        anim_refresh(g, P);
    }
}

/// loc_00C5B6: states $17/$18.
fn anim_c5b6(g: &mut Game) {
    let d1 = state(g);
    g.d1_byte(d1);
    if d1 == 0x17 || d1 == 0x18 {
        anim_step(g, P);
        return;
    }
    if d1 < 0x0F {
        anim_jump_frame(g);
        return;
    }
    if d1 >= 0x11 {
        g.ram.set_u8(P + FRAME, 1);
    }
    anim_refresh(g, P);
}
