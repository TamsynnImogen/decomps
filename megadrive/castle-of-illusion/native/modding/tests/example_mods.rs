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
