//! The playground's fixed library offers — wasm has no filesystem, so
//! this host embeds their source zips at build time through the ONE
//! packer's build door over `pkgs/<name>/rut` (provider-bearing packages
//! carry their committed provider artifacts in the zip).
fn main() {
    rut_native::embed_zip(std::path::Path::new("../../pkgs/ink/rut"), "ink");
    rut_native::embed_zip(std::path::Path::new("../../pkgs/http/rut"), "http");
    rut_native::embed_zip(std::path::Path::new("../../pkgs/flow/rut"), "flow");
    rut_native::embed_zip(std::path::Path::new("../../pkgs/json/rut"), "json");
}
