//! Compiles in the translated game code when it has been generated from
//! the user's ROM (`make recomp`: tools/recomp/gen_rust.py writes
//! build/recomp/coi_recomp.rs). Without it the crate builds the runtime
//! only and the `translated` module is absent.
use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(coi_recomp)");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = manifest.join("../../build/recomp/coi_recomp.rs");
    println!("cargo::rerun-if-changed={}", src.display());
    if src.exists() {
        let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("coi_recomp.rs");
        std::fs::copy(&src, out).expect("copy generated code");
        println!("cargo::rustc-cfg=coi_recomp");
    }
}
