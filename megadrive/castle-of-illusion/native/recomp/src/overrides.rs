//! Hand-written replacements for translated routines.

use crate::rt::M;

/// PlayerHandler ($00AEA2), the player object's handler. With
/// `M::native_player` the hand-translated coi_gameplay::player runs its
/// body (everything but the camera call, which stays translated);
/// otherwise the generated code runs.
pub fn player_handler(m: &mut M) -> u32 {
    if !m.native_player {
        return (m.original)(m, 0x00AEA2);
    }
    use coi_gameplay::player::{player_handler_body, CameraCall};
    use coi_gameplay::state::Game;
    let ram = std::mem::take(&mut m.ram);
    let rom = std::mem::take(&mut m.rom);
    let mut g = Game::new(ram, &rom);
    let cam = player_handler_body(&mut g);
    let (ram, sounds, untranslated) = (g.ram, g.sounds, g.untranslated);
    m.ram = ram;
    m.rom = rom;
    if let Some(what) = untranslated {
        panic!("native player reached an untranslated path: {what}");
    }
    for id in sounds {
        play_sound(m, id);
    }
    const P: u32 = 0xFF_DC00;
    match cam {
        // loc_00AEFA: jmp sub_00F6E4
        CameraCall::Normal => (m.dispatch)(m, 0x00F6E4),
        // loc_00AF3A: the camera looks at the saved death position
        CameraCall::AtDeathPosition => {
            let (x, y) = (m.rw(P + 0x10), m.rw(P + 0x14));
            m.push16(x);
            m.push16(y);
            let (dx, dy) = (m.rw(0xFF_F342), m.rw(0xFF_F344));
            m.ww(P + 0x10, dx);
            m.ww(P + 0x14, dy);
            m.push32(0x00AF52);
            let r = (m.dispatch)(m, 0x00F6E4);
            assert_eq!(r, 0x00AF52);
            let y = m.pop16();
            m.ww(P + 0x14, y);
            let x = m.pop16();
            m.ww(P + 0x10, x);
            m.pop32() & 0xFF_FFFF
        }
    }
}

/// PlaySound ($079F86) with SoundId already set by the caller.
fn play_sound(m: &mut M, id: u8) {
    m.ram.set_u8(coi_gameplay::state::addr::SOUND_ID, id);
    m.push32(0);
    let r = (m.dispatch)(m, 0x079F86);
    assert_eq!(r, 0);
}
