//! The probe's fixed offer embeds `json` — a pure-rut package: no crate
//! carries its zip, so the loose-file lane's world reads the zip this
//! build script packs through the ONE packer's build door. (Directory
//! workloads walk their own `[deps]` and need none of this.)
fn main() {
    rut_native::embed_zip(std::path::Path::new("../../pkgs/json/rut"), "json");
}
