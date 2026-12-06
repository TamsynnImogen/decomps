//! Link against SDL3. Looks in $COI_SDL3_DIR, then the project's
//! build/sdl3 (tools/build/setup_sdl3.sh), then the system linker path.
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=COI_SDL3_DIR");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let candidates = std::env::var("COI_SDL3_DIR")
        .map(|d| vec![PathBuf::from(d)])
        .unwrap_or_else(|_| vec![manifest.join("../../build/sdl3")]);
    for dir in candidates {
        for lib in ["lib64", "lib"] {
            let p = dir.join(lib);
            if p.join("libSDL3.so").exists() {
                let p = p.canonicalize().unwrap();
                println!("cargo:rustc-link-search=native={}", p.display());
                // Binaries and tests find the library without installing it.
                println!("cargo:rustc-link-arg=-Wl,-rpath,{}", p.display());
            }
        }
    }
    println!("cargo:rustc-link-lib=dylib=SDL3");
}
