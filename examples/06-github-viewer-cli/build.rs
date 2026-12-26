//! `json` is a pure-rut package — no crate carries its zip. The
//! hand-mounted world (`src/world.rs`, the suite's and the expected
//! table's) reads the zip this build script packs through the ONE
//! packer's build door; the binary's own chain walks the same directory
//! through the manifest's path row.
fn main() {
    rut_native::embed_zip(std::path::Path::new("../../pkgs/json/rut"), "json");
}
