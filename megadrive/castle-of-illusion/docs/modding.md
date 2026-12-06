# Modding

Implemented in `native/modding` (crate `coi-modding`), tested in
`cargo test`. Mods never modify the ROM: they layer files over the asset
cache the engine generates from the user's own ROM.

## Package layout

```text
my.mod-id/
    mod.json          manifest (required)
    textures/  sprites/  backgrounds/  animations/
    audio/  levels/  objects/  scripts/  ui/
```

Any file inside the directory is an asset at its relative path (forward
slashes). A mod can also be a `.zip` file in the mods directory with
`mod.json` at the archive root (`native/modding/src/zip.rs`: stored or
deflate entries, CRC-32 checked; encryption, zip64 and other methods are
rejected with an error, as are entry names that are absolute, contain
`..` or are not in normal form). Both kinds are read through
`InstalledMod::read`.

## mod.json

```json
{
  "id": "example.hd-mickey",
  "name": "HD Mickey",
  "version": "1.0.0",
  "engine": "^0.1",
  "authors": ["…"],
  "description": "…",
  "dependencies": [{ "id": "example.hd-base", "version": "^1.0" }],
  "optional_dependencies": [],
  "conflicts": ["other.recolour"],
  "load_after": [],
  "load_before": [],
  "gameplay_affecting": false
}
```

* `id`: `[a-z][a-z0-9_.-]{2,63}`; unique; never reused for another mod.
* `version`: `MAJOR.MINOR.PATCH`.
* Version requirements: `*`, `1.2.3`, `>=1.2`, `<2`, `^1.2`, `~1.2`, and
  comma-separated combinations.
* Unknown fields are rejected, so typos surface immediately.
* `gameplay_affecting` must be `true` for any mod that changes simulation
  data (collision, object definitions, balance, level layouts). Replays
  record the active gameplay-affecting mods.

## Enable/disable and load order

`mods/profile.json`: `{ "enabled": ["a.mod", "b.mod"] }`. Later = higher
priority. Resolution (`resolve::resolve`):

1. Each enabled mod must accept the engine version.
2. Required dependencies must be installed, **enabled** and version-
   compatible. They are never switched on silently.
3. A conflict declared by either side blocks both.
4. Order: dependencies first, then `load_after`/`load_before`, ties broken
   by profile order. Cycles are reported.
5. All problems are reported together.

## Asset overrides and conflicts

`overlay::Overlay`: base cache first, then mods in load order; the last
provider of a path wins. `conflicts()` lists every path provided by more
than one mod (with the winner and whether it replaces an original asset);
`base_overrides()` lists original assets replaced. Paths that are absolute,
contain `..`/`.`/empty segments or drive letters are rejected, and
symlinks are ignored during discovery, so a mod cannot reach outside its
directory.

## Planned

* Typed definition files (JSON5) for characters, enemies, levels,
  animations, collision, balance, UI; schema-validated, merged by id.
* Lua scripting for events and custom modes, sandboxed (no filesystem or
  OS access; deterministic API; fixed-step callbacks only).
* A mod manager UI showing conflicts and overrides.
