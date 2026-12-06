//! The example mods shipped in the repository must always load cleanly.

use coi_modding::{discovery, overlay::Overlay, resolve::resolve, ENGINE_VERSION};
use std::path::Path;

#[test]
fn repository_example_mods_resolve() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods");
    let (mods, errors) = discovery::scan(&dir);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(mods.iter().any(|m| m.manifest.id == "example.hello"));

    let enabled: Vec<String> = mods.iter().map(|m| m.manifest.id.clone()).collect();
    let manifests: Vec<_> = mods.iter().map(|m| m.manifest.clone()).collect();
    let order = resolve(&manifests, &enabled, ENGINE_VERSION).expect("resolves");

    let mut overlay = Overlay::new();
    for id in &order {
        let m = mods.iter().find(|m| &m.manifest.id == id).unwrap();
        overlay.add_mod(id, m.files.iter().map(String::as_str)).unwrap();
    }
    assert!(overlay.lookup("ui/README.txt").is_some());
}

#[test]
fn zip_mod_beside_directory_mod() {
    use coi_modding::discovery::{scan, ModSource};
    let dir = std::env::temp_dir().join(format!("coi-zipmods-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("plain/assets")).unwrap();
    std::fs::write(dir.join("plain/mod.json"), br#"{"id":"plain.mod","name":"Plain","version":"1.0.0","engine":"^0.1"}"#).unwrap();
    std::fs::write(dir.join("plain/assets/a.txt"), b"a").unwrap();
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/sample_mod.zip"), dir.join("sample.zip")).unwrap();
    let (mods, errors) = scan(&dir);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(mods.len(), 2);
    let z = mods.iter().find(|m| m.manifest.id == "zip.sample").unwrap();
    assert!(matches!(z.source, ModSource::Zip(_)));
    assert_eq!(z.files, ["assets/hello.txt"]);
    assert_eq!(z.read("assets/hello.txt").unwrap().len(), 600);
    assert!(z.read("../escape").is_err());
    let p = mods.iter().find(|m| m.manifest.id == "plain.mod").unwrap();
    assert_eq!(p.read("assets/a.txt").unwrap(), b"a");
    std::fs::remove_dir_all(dir).unwrap();
}
