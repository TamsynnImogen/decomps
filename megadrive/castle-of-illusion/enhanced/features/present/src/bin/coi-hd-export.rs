//! Writes the replacement-art reference package (a template texture pack
//! plus guides and metadata) for the stage being played at a frame.
//!
//! usage: coi-hd-export ROM OUT_DIR [--scale K] [--style nearest|scale2x] [--frame N] [--script S]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: coi-hd-export ROM OUT_DIR [--scale K] [--style nearest|scale2x] [--frame N] [--script S]");
        std::process::exit(2);
    }
    let rom = std::fs::read(&args[1]).expect("ROM");
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let scale: usize = opt("--scale").map_or(4, |v| v.parse().unwrap());
    let style = match opt("--style").as_deref() {
        Some("scale2x") => coi_present::export::Style::Scale2x,
        _ => coi_present::export::Style::Nearest,
    };
    let frame: u64 = opt("--frame").map_or(3000, |v| v.parse().unwrap());
    let script = coi_present::play::parse_script(&opt("--script").unwrap_or(coi_present::play::FOREST_SCRIPT.into()));
    let m = coi_present::play::play_to(rom.clone(), frame, &script);
    // watch the next 512 frames with no input after `frame` (the player
    // stays put) for animated tiles and palette changes
    let still: Vec<_> = script.iter().filter(|s| s.0 < frame).map(|&(f, n, b)| (f, n.min(frame - f), b)).collect();
    let changes = coi_present::play::watch(rom, frame, frame + 512, &still);
    match coi_present::export::export(&m, &changes, std::path::Path::new(&args[2]), scale, style) {
        Ok(s) => println!("{s}"),
        Err(e) => {
            eprintln!("coi-hd-export: {e}");
            std::process::exit(1);
        }
    }
}
