//! Embeds `../rut` as the crate's source zip — the ONE artifact: the
//! bytes `rut pack pkgs/bench_cross/rut` answers (what `rut publish`
//! uploads).
fn main() {
    println!("cargo:rerun-if-changed=../rut");
    let bytes =
        rut_native::pack_dir(std::path::Path::new("../rut")).expect("the package directory packs");
    let out =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("pkg.zip");
    std::fs::write(&out, bytes).expect("write the embedded zip");
}
