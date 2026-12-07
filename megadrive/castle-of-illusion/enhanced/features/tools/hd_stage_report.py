#!/usr/bin/env python3
"""Stage HD test report: coverage, gameplay identity across modes,
performance and the missing-asset package, from coi-hd-play runs.

usage: hd_stage_report.py RUN_DIR OUT_DIR
RUN_DIR holds run_hd.json (with --missing missing/), run_classic.json,
run_enhanced.json, run_hybrid.json, run_hd_fallback_original.json,
bench_hd_t{0,8,4}.json, run_hd_window.json, run_classic_window.json and
optionally sprite_identity_all.txt and conversion_report.json.
Writes OUT_DIR/COVERAGE.md, PERFORMANCE.md and
COI-Forest-Stage-0-0-Missing-Assets.zip.
"""
import json, sys, zipfile
from pathlib import Path


def load(p):
    return json.loads(p.read_text()) if p.exists() else None


def pct(a, b):
    return f"{100.0 * a / b:.2f}%" if b else "n/a"


def main():
    run, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    hd = load(run / "run_hd.json")
    c = hd["coverage_stage_00"]
    modes = {n: load(run / f) for n, f in [("Classic", "run_classic.json"), ("Enhanced", "run_enhanced.json"), ("HD Remastered (fallback Enhanced)", "run_hd.json"),
                                            ("HD Remastered (fallback Original)", "run_hd_fallback_original.json"), ("Hybrid (player, enemies, HUD off)", "run_hybrid.json"),
                                            ("HD Remastered, window, real time", "run_hd_window.json"), ("Classic, window, real time", "run_classic_window.json")]}
    sp = c["sprite_frames"]
    visible = [s for s in sp if s["distinct_silhouettes_seen"] > 0]
    invisible = [s for s in sp if s["distinct_silhouettes_seen"] == 0]
    replaced = [s for s in visible if set(s["status"]) <= {"Replaced", "Flipped"}]
    missing = [s for s in visible if "Missing" in s["status"]]
    other = [s for s in visible if s not in replaced and s not in missing]
    cells = c["original_cells"]
    ps = c["plane_samples"]
    tot = ps["sections"] + ps["blocks"] + ps["tiles"] + ps["original"]
    so = c["sprite_output_pixels"]
    L = []
    w = L.append
    w("# Stage 0-0 HD test: coverage report\n")
    w(f"Run: `coi-hd-play --bot stage00` (pad input only, deterministic), stage 0-0 from frame {hd['stage_00']['level_start_frame']} to {hd['stage_00']['stage_end_frame']} "
      f"({c['frames']} frames of play counted). Packs, in load order: " + ", ".join(f"*{n}*" for n in hd["packs"]) + ".\n")
    w(f"Pack load problems: {len(hd['pack_problems'])}.\n")
    w("## Gameplay is identical in every mode\n")
    w("| Mode | Frames | RAM digest after the run |\n|---|---|---|")
    for n, r in modes.items():
        if r:
            w(f"| {n} | {r['frames']} | `{r['ram_digest']}` |")
    digests = {r["ram_digest"] for r in modes.values() if r}
    w(f"\n{'All runs end with the same digest of the 64 KiB work RAM, folded over every frame: the graphics mode does not change the game.' if len(digests) == 1 else 'DIGESTS DIFFER: gameplay depends on the mode.'}\n")
    w("## Summary\n")
    w("| | Count |\n|---|---|")
    w(f"| Sprite frames encountered (distinct keys) | {len(sp)} |")
    w(f"| … replaced from the sprite pack | {len(replaced)} |")
    w(f"| … missing a replacement (drawn from the fallback) | {len(missing)} |")
    w(f"| … other (wrong size / disabled) | {len(other)} |")
    w(f"| … invisible (the frame draws no pixels) | {len(invisible)} |")
    w(f"| Unmapped sprite pixels (drawn by no object) | {c['unowned_sprite_pixels_1x']} |")
    w(f"| Plane samples from sections / blocks / tiles | {pct(ps['sections'], tot)} / {pct(ps['blocks'], tot)} / {pct(ps['tiles'], tot)} |")
    w(f"| Plane samples from the original (fallback) | {pct(ps['original'], tot)} |")
    w(f"| Distinct plane/HUD cells drawn from the original | {sum(1 for x in cells if x['frames'])} ({sum(1 for x in cells if x['frames'] and x['animated'])} animated plane-A tiles, {sum(1 for x in cells if x['frames'] and x['plane'] == 'window')} HUD) |")
    w(f"| Sprite output pixels replaced / fallback | {pct(so['replaced'], so['replaced'] + so['original'])} / {pct(so['original'], so['replaced'] + so['original'])} |")
    w(f"| Output pixels drawn by the Enhanced fallback | {c['output_pixels_from_enhanced_fallback']:,} ({c['output_pixels_from_enhanced_fallback'] / c['frames']:.0f} per frame of 1,146,880) |")
    w("\nComplete HD coverage is **not** reached: the assets below still fall back.\n")
    w("## Missing replacements\n")
    w("### Sprite frames\n")
    w("| Key | Object type | Size | Frames shown | Note |\n|---|---|---|---|---|")
    notes = {"$03": "hit stars / score sparkle (enemy defeated, item collected)", "$01": "Mickey: animation $1C (bounce/jump) is frozen at frame 1, one past its one-frame list; the game draws the word after the list. The artwork kit's player export only went through each list, so this pose was never exported."}
    for s in missing:
        w(f"| `{s['key']}` | {', '.join(s['object_types'])} | {s['size'][0]}x{s['size'][1]} | {s['frames']} | {notes.get(s['object_types'][0], '')} |")
    w("\n### Plane and HUD cells (8x8 tiles)\n")
    w("| Plane | VRAM tile | Palette line | Key | Frames shown | Note |\n|---|---|---|---|---|---|")
    for x in sorted(cells, key=lambda x: (x["plane"], x["vram_tile"], x["key"])):
        note = "animated (sections skip it; one tile key per animation state)" if x["animated"] else ("score digit never shown in this run; exported from VRAM" if x["frames"] == 0 else "")
        w(f"| {x['plane']} | {x['vram_tile']} | {x['palette_line']} | `{x['key']}` | {x['frames']} | {note} |")
    w("\n### Invisible frames (no art needed)\n")
    for s in invisible:
        w(f"* `{s['key']}` (type {', '.join(s['object_types'])}): its mapping draws VRAM tile 0 (blank); shown {s['frames']} frames. Type $07 is the round-exit doorway (docs/objects.md).")
    w("\n## Replaced sprite frames\n")
    w("| Key | Category | Object type | Size | Frames shown |\n|---|---|---|---|---|")
    for s in replaced:
        w(f"| `{s['key']}` | {s['category']} | {', '.join(s['object_types'])} | {s['size'][0]}x{s['size'][1]} | {s['frames']} |")
    conv = load(run / "conversion_report.json")
    if conv:
        w(f"\nThe sprite pack holds {conv['kept']} frame keys; the rest were not shown in this run (other actions, other stages).\n")
    w("## Fallbacks and limitations\n")
    w("* **Original / Enhanced fallback:** what has no replacement is drawn from the original (enlarged) or the Enhanced picture (`--fallback`), "
      "per output pixel where no replaced art is visible. Sprite edges drawn from the Enhanced picture over HD planes can carry a thin rim of the original plane's colours (the filter blends with original neighbours).")
    w("* **Palette cycling:** stage 0-0 has none. Fades are followed (per palette line and channel, against the pack's reference palette) for planes and sprites alike; the end-of-stage fade-out was checked in the shots.")
    w("* **Sprite masking and limits:** replaced sprites are drawn only on lines where the VDP drew their pieces (masking behind the HUD, the 20-sprites-per-line limit); a sprite cut mid-line by the 320-dots limit is drawn whole.")
    w("* **Silhouettes:** a replacement is drawn inside the original frame's box only; its alpha may differ from the original's inside the box.")
    w("* **Animated plane tiles** (sprouts, VRAM 365–368) are left to tile replacements, never sections: one replacement per animation state.")
    ident = run / "sprite_identity_all.txt"
    if ident.exists():
        lines = [l for l in ident.read_text().splitlines() if "pictures" in l]
        ok = sum(1 for l in lines if "differing from classic 0 " in l)
        pics = sum(int(l.split(":")[1].split()[0]) for l in lines)
        w(f"\n**Sprite placement check:** in {ok} of {len(lines)} recordings ({pics:,} pictures), replacing every displayed object by its own original image at 4x gives exactly the classic picture (`coi-sprite-identity`).\n")
    (out / "COVERAGE.md").write_text("\n".join(L) + "\n")

    # performance
    P = ["# Stage 0-0 HD test: performance\n", "Machine: AMD Ryzen 7 260 (8 cores, 16 threads), Radeon 780M; Linux; CPU renderer (`render_hd`), 1280x896 (4x).\n",
         "| Run | Threads | Render avg | p99 | Max | 1% low | CPU (of one core) | Presented fps (avg / 1% low) | Peak RSS |", "|---|---|---|---|---|---|---|---|---|"]
    for n, f in [("HD headless", "bench_hd_t0.json"), ("HD headless", "bench_hd_t8.json"), ("HD headless", "bench_hd_t4.json"), ("Classic headless", "run_classic.json"), ("Enhanced headless", "run_enhanced.json"),
                 ("HD window (vsync, real time)", "run_hd_window.json"), ("Classic window (vsync, real time)", "run_classic_window.json")]:
        r = load(run / f)
        if not r:
            continue
        p = r["performance"]
        rr, pr = p["render"], p["presented_frame_interval"]
        pres = f"{pr['fps_equivalent_avg']:.1f} / {pr['one_percent_low_fps']:.1f}" if pr else "—"
        P.append(f"| {n} ({r['mode']}) | {p['threads'] if r['mode'] == 'Hd' else 1} | {rr['avg_ms']:.2f} ms | {rr['p99_ms']:.2f} ms | {rr['max_ms']:.2f} ms | {rr['one_percent_low_fps']:.0f} fps | {p['cpu_percent_of_one_core']:.0f}% | {pres} | {p['rss_mib']['peak']:.0f} MiB |")
    b = load(run / "bench_hd_t0.json")["performance"]
    win = load(run / "run_hd_window.json")
    P.append(f"\n* Texture loading: {b['png_files_decoded_at_load']} PNG files, {b['decoded_texture_mib']:.1f} MiB decoded, {b['texture_load_ms']:.0f} ms; **{b['png_files_decoded_during_play']} PNG files decoded during play**.")
    P.append(f"* RAM: {b['rss_mib']['before_packs']:.0f} MiB before the packs, {b['rss_mib']['after_packs']:.0f} MiB after; peak {b['rss_mib']['peak']:.0f} MiB.")
    if win:
        wp = win["performance"]
        g = wp["gpu_busy_percent_samples"]
        P.append(f"* GPU (window run): busy {sum(g) / len(g):.1f}% on average ({len(g)} samples of the kernel's gpu_busy_percent, whole GPU); system VRAM in use {wp['system_vram_used_mib']['before_window']:.0f} MiB before the window, {wp['system_vram_used_mib']['after_window']:.0f} MiB after. Uploads: {wp['uploads_per_frame']} per frame; pack textures stay in system memory (CPU renderer).")
        P.append("* Presented-frame 1% lows in the window runs come from the game's own loading pauses (no VBlank while a round loads), equally in Classic.")
    P.append("* Texture cache: every pack image is decoded once at load; per frame, each worker thread caches tile and block lookups; section lookups are direct.")
    P.append("* Headless CPU percentages include the game running as fast as it can; the window runs are paced to the console's 59.92 Hz.")
    (out / "PERFORMANCE.md").write_text("\n".join(P) + "\n")

    # missing-asset package
    md = run / "missing"
    z = out / "COI-Forest-Stage-0-0-Missing-Assets.zip"
    readme = f"""Castle of Illusion - stage 0-0: assets still without HD replacements
===================================================================

From the HD test run (coi-hd-play --bot stage00, packs: {', '.join(hd['packs'])}).
Private artwork development reference; not a texture pack. No ROM.

sprites/KEY.png              original frame, 1x, RGBA (alpha = transparency)
sprites/KEY_mask.png         white = drawn pixel
sprites/KEY_x4_template.png  the original enlarged 4x: the exact size and
                             placement a 4x replacement must have
tiles/PLANE_KEY*.png         the same for 8x8 plane cells (A = level,
                             HUD = window plane)
missing_sprites.json         per frame: key, size, origin (object position
                             in the image), object types, animation table,
                             animation id, frame, mapping, mirrored, tile
                             base, palette lines, frames shown in the run
missing_tiles.json           per cell: tile key, plane, VRAM tile, palette
                             line, animated, frames shown (0 = exported
                             from VRAM, never drawn in this run)
COVERAGE.md                  the coverage report of this run

How to deliver replacements (enhanced/features/docs/texture-packs.md):
* sprite frame: PNG of KEY_x4_template.png's size, listed under "sprites"
  with "key": "KEY" and a category (player, enemies, objects,
  collectibles, effects). A frame ending in h is the n frame mirrored: one
  of the two is enough (the renderer flips the other).
* tile: 32x32 PNG listed under "tiles" with the key (HUD: "category":
  "hud"). Animated tiles: one PNG per key (one per animation state).
"""
    with zipfile.ZipFile(z, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("README.txt", readme)
        zf.write(out / "COVERAGE.md", "COVERAGE.md")
        for f in sorted(md.rglob("*")):
            if f.is_file():
                zf.write(f, str(f.relative_to(md)))
    with zipfile.ZipFile(z) as zf:
        assert zf.testzip() is None
        n = len(zf.namelist())
    print(f"{out / 'COVERAGE.md'}, {out / 'PERFORMANCE.md'}, {z} ({n} files, {z.stat().st_size / 1024:.0f} KiB)")


if __name__ == "__main__":
    main()
