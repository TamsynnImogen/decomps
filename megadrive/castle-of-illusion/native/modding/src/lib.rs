//! Mod packages for the native engine.
//!
//! * [`manifest`]  – `mod.json` format and validation.
//! * [`version`]   – versions and version requirements.
//! * [`resolve`]   – dependency/conflict checks and deterministic load order.
//! * [`overlay`]   – which file wins for each asset path; conflict reports.
//! * [`discovery`] – scanning a mods directory; enable/disable profile.
//!
//! Mods never modify the original ROM. They layer files over the asset
//! cache that the engine generates locally from the user's ROM.

pub mod discovery;
pub mod manifest;
pub mod overlay;
pub mod resolve;
pub mod version;
pub mod zip;

pub use manifest::Manifest;
pub use version::{Version, VersionReq};

/// Version of the mod interface offered by this engine build.
pub const ENGINE_VERSION: Version = Version::new(0, 1, 0);
