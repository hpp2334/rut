//! The probe's fixed offers embed the provider-bearing ink package and the
//! pure-rut json package through the ONE packer's build door.
fn main() {
    rut_native::embed_zip(std::path::Path::new("../../pkgs/ink/rut"), "ink");
    rut_native::embed_zip(std::path::Path::new("../../pkgs/json/rut"), "json");
}
