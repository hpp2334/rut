//! The playground's pure-rut library offers — wasm has no filesystem,
//! so this host embeds their source zips at build time: the ONE packer's
//! build door over `pkgs/<name>/rut`. (The packages with host rows ride
//! their own crates.)
fn main() {
    rut_native::embed_zip(std::path::Path::new("../../pkgs/flow/rut"), "flow");
    rut_native::embed_zip(std::path::Path::new("../../pkgs/json/rut"), "json");
}
