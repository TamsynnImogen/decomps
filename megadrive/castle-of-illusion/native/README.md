# Native engine (Rust workspace)

```sh
cargo test          # or: make native-test (from the project root)
```

| Crate | Path | State |
|---|---|---|
| `coi-engine` | `engine/` | fixed point, RNG, timestep, input, replay |
| `coi-gameplay` | `gameplay/` | player physics, camera and plane B parallax (verified against recordings) |
| `coi-modding` | `modding/` | manifests, versions, resolution, overlay, profile |
| `coi-assets` | `assets/` | ROM identification, Nemesis/Enigma/palette/tile decoding, derived-data cache, round recipes + plane rendering |
| `coi` | `frontend/` | frontend binary: round viewer (`cargo run --release -p coi -- --level 1 --round 0`) |
| `coi-platform` | `platform/` | SDL3 window/framebuffer, keyboard + gamepad input, audio device |

`coi-platform` needs SDL3: run `tools/build/setup_sdl3.sh` once (builds it
into `build/sdl3` without root). It is not a default member, so plain
`cargo test` does not need SDL; `cargo test --workspace` builds everything
(its test runs headless: offscreen video, dummy audio).
`cargo run -p coi-platform --example probe` reports the real drivers.

Planned crates (gameplay, assets, render, audio, platform, frontend) and the
reasons for their order are in `docs/native-engine-architecture.md`.
The brief's `native/{gameplay,renderer,audio,input,platform}` folders will
be created as crates when work on them starts, not as empty placeholders.
