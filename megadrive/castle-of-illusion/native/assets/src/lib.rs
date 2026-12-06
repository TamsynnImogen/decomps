//! The game's data, read from the user's ROM.
//!
//! * [`rom`]         – locate and identify the ROM (SHA-256).
//! * [`compression`] – Nemesis and Enigma decoders.
//! * [`palette`]     – 9-bit colours and sparse palette lists.
//! * [`tiles`]       – 4bpp tiles and tilemap entries.
//! * [`cache`]       – derived-asset cache keyed by the ROM hash.
//! * [`rounds`]      – round load recipes, plane rendering.
//!
//! Each decoder is a port of the Python tool that was verified against the
//! game's own routine, and is itself checked against that tool's output
//! for every inventoried block (tests/decode_all.rs).

pub mod cache;
pub mod compression;
pub mod palette;
pub mod rounds;
pub mod rom;
pub mod sha256;
pub mod tiles;
