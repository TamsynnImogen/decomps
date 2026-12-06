# Mods

Each subdirectory with a `mod.json` is one mod. See `docs/modding.md` for
the manifest format, load-order rules and asset paths.

`profile.json` here (created by the engine) lists enabled mods in priority
order. Mods must never contain original game assets; they layer files over
the asset cache the engine builds locally from the user's own ROM.
