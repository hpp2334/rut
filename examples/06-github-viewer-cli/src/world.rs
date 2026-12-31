//! Example 06's ONE world loader: the project directory packed through the
//! packer over an empty closed-world depot (all deps are local path rows).

#![allow(dead_code)]

use rut_driver::Bundle;

pub fn load_project() -> Result<Bundle, String> {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    let root = rut_native::resolve_cwd(base).map_err(|e| e.to_string())?;
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)
        .map_err(|e| e.to_string())?;
    Bundle::parse(packed.bytes()).map_err(|e| e.to_string())
}
