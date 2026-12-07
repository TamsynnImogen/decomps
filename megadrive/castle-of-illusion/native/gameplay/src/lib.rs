//! Castle of Illusion gameplay.
//!
//! * [`state`]  – the game state: the original work RAM image, named
//!   fields, ROM tables (docs/native-engine-architecture.md, "Game state").
//! * [`player`] – the player object, translated from the ROM routines and
//!   checked call for call against them (tests/routine_cases.rs).
//! * [`player_input`], [`player_physics`], [`camera`] – earlier
//!   behavioural models, verified against the ROM; the translated code
//!   reuses `player_input`.
//!
//! No Mega Drive hardware (VDP, DMA, Z80, interrupts) is modelled here.

pub mod camera;
pub mod player;
pub mod player_input;
pub mod player_physics;
pub mod state;
