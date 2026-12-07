//! coi-video-check NAME.snap [--dump DIR]
//! Draws the picture from every snapshot that has a recorded picture of the
//! original in the next frame (NAME.video) and counts differing pixels.
//! With --dump, writes the first differing pair as PPM files.
use coi_recomp::render::{self, MAX_W, H};
use coi_recomp::snapshot::{self, Recording};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = PathBuf::from(&args[0]);
    let dump = args.iter().position(|a| a == "--dump").map(|i| PathBuf::from(&args[i + 1]));
    let rec = Recording::load(&path).unwrap();
    let video = snapshot::load_video(&path.with_extension("video")).unwrap();
    let mut m = coi_recomp::machine(Vec::new());
    let (mut ok, mut bad, mut first) = (0, 0, None);
    let mut out = vec![0u32; MAX_W * H];
    for (f, w, h, px) in &video {
        let off: i32 = std::env::var("OFF").map(|v| v.parse().unwrap()).unwrap_or(0);
        let Some(s) = rec.snapshots.iter().find(|s| s.frame == f - off) else { continue };
        snapshot::load(&mut m, s);
        let mut width = 0;
        for y in 0..H.min(*h) {
            width = render::render_line(&m.vdp, y, &mut out[y * MAX_W..(y + 1) * MAX_W]);
        }
        let n = if width != *w { w * h } else { snapshot::picture_diff(&out, *w, *h, px) };
        if n == 0 {
            ok += 1;
        } else {
            bad += 1;
            if first.is_none() {
                first = Some((*f, n));
                if let Some(d) = &dump {
                    std::fs::create_dir_all(d).unwrap();
                    let name = rec.name.clone();
                    let mut a = format!("P6 {w} {h} 255\n").into_bytes();
                    let mut b = a.clone();
                    for y in 0..*h {
                        for x in 0..*w {
                            let c = out[y * MAX_W + x];
                            a.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
                            let o = px[y * w + x] as u32;
                            b.extend_from_slice(&[((o >> 11) << 3) as u8, (((o >> 5) & 63) << 2) as u8, ((o & 31) << 3) as u8]);
                        }
                    }
                    std::fs::write(d.join(format!("{name}_{f}_native.ppm")), a).unwrap();
                    std::fs::write(d.join(format!("{name}_{f}_original.ppm")), b).unwrap();
                }
            }
        }
    }
    print!("{}: {ok}/{} pictures identical", rec.name, ok + bad);
    if let Some((f, n)) = first {
        print!(", first difference at frame {f} ({n} pixels)");
    }
    println!();
}
