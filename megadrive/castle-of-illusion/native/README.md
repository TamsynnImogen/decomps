# Native engine (Rust workspace)

```sh
cargo test          # or: make native-test (from the project root)
```

| Crate | Path | State |
|---|---|---|
| `coi-engine` | `engine/` | fixed point, RNG, timestep, input, replay |
| `coi-gameplay` | `gameplay/` | player physics (verified against recordings) |
| `coi-modding` | `modding/` | manifests, versions, resolution, overlay, profile |

Planned crates (gameplay, assets, render, audio, platform, frontend) and the
reasons for their order are in `docs/native-engine-architecture.md`.
The brief's `native/{gameplay,renderer,audio,input,platform}` folders will
be created as crates when work on them starts, not as empty placeholders.
