//! Hardware-independent core of the native engine.
//!
//! Nothing in this crate knows about windows, GPUs, audio devices or the Mega
//! Drive's chips. It holds the pieces of simulation that must behave exactly
//! like the original game, plus the machinery to prove that they do:
//!
//! * [`fixed`]    – 16.16 fixed point with the 68000's wrapping arithmetic.
//! * [`rng`]      – the game's random number generator, bit-exact.
//! * [`timestep`] – deterministic fixed-step scheduling at the console's
//!                  real frame rate, decoupled from the render rate.
//! * [`input`]    – controller state in a platform-neutral form.
//! * [`replay`]   – input recordings and earliest-divergence detection.
//!
//! Every behaviour that copies the original is documented with the ROM
//! address it comes from and the evidence level from `docs/methodology.md`.

pub mod fixed;
pub mod input;
pub mod replay;
pub mod rng;
pub mod timestep;
