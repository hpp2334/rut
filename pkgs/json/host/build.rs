//! Embeds `../rut` as the crate's source zip — the ONE artifact: the
//! bytes `rut pack pkgs/json/rut` answers (what `rut publish` uploads).
fn main() {
    rut_native::embed_zip(std::path::Path::new("../rut"), "pkg");
}
