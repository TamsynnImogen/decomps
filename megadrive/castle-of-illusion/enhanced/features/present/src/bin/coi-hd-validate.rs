//! Checks a texture pack against a reference package from coi-hd-export.
//!
//! usage: coi-hd-validate PACK_DIR TEMPLATE_DIR
//! Exit status 1 when any error is found.

use coi_present::validate::{validate, Level};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: coi-hd-validate PACK_DIR TEMPLATE_DIR");
        std::process::exit(2);
    }
    match validate(args[1].as_ref(), args[2].as_ref()) {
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
