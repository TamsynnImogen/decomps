//! Checks a texture pack against a reference package from coi-hd-export.
//!
//! usage: coi-hd-validate PACK_DIR TEMPLATE_DIR
//!        coi-hd-validate PACK_DIR --sprites ROM   (sprite entries)
//! Exit status 1 when any error is found.

use coi_present::validate::{validate, validate_sprites, Level};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 && !(args.len() == 4 && args[2] == "--sprites") {
        eprintln!("usage: coi-hd-validate PACK_DIR TEMPLATE_DIR | coi-hd-validate PACK_DIR --sprites ROM");
        std::process::exit(2);
    }
    let r = if args.len() == 4 { std::fs::read(&args[3]).map_err(|e| e.to_string()).and_then(|rom| validate_sprites(args[1].as_ref(), &rom)) } else { validate(args[1].as_ref(), args[2].as_ref()) };
    match r {
        Err(e) => {
            eprintln!("coi-hd-validate: {e}");
            std::process::exit(2);
        }
        Ok(f) => {
            for x in &f {
                println!("{:?}: {}: {}", x.level, x.asset, x.text);
            }
            let errors = f.iter().filter(|x| x.level == Level::Error).count();
            println!("{} findings, {errors} errors", f.len());
            std::process::exit((errors > 0) as i32);
        }
    }
}
