//! Castle of Illusion as native code: the game's 68000 routines translated
//! to Rust from the user's ROM (tools/recomp/gen_rust.py, build/recomp,
//! never committed), running on a small machine model (`rt`, `vdp`), with
//! hand-translated routines (coi-gameplay) substituted where they exist
//! (`overrides`). See docs/native-engine-architecture.md,
//! "Translated code".

pub mod overrides;
pub mod render;
pub mod replay;
pub mod rt;
pub mod snapshot;
pub mod sound_log;
pub mod vdp;

#[cfg(coi_recomp)]
#[allow(unused_assignments, unused_variables, unused_mut, unused_parens, unreachable_code, clippy::all, non_snake_case)]
pub mod translated {
    include!(concat!(env!("OUT_DIR"), "/coi_recomp.rs"));
}

/// Whether the translated code was compiled in (it needs the user's ROM).
pub const HAVE_TRANSLATION: bool = cfg!(coi_recomp);

/// A machine ready to run the translated code.
pub fn machine(rom: Vec<u8>) -> rt::M {
    #[allow(unused_mut)]
    let mut m = rt::M::new(rom);
    #[cfg(coi_recomp)]
    {
        m.dispatch = translated::dispatch;
        m.original = translated::original;
    }
    m
}
