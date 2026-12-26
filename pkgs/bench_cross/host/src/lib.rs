//! The `bench_cross` package's crate — the package's one door to a
//! Rust host: the source zip ([`ZIP`]) and the fold door ([`pkg`]),
//! carrying the two nops' bodies.

mod bench_cross;

/// The package's source zip — byte-identical to `rut pack
/// pkgs/bench_cross/rut`.
pub const ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pkg.zip"));

/// The package as its crate hands it over — BOTH halves: the zip and
/// the benchmark's bodies.
pub fn pkg() -> rut_driver::Package {
    rut_driver::Package::with_hosts(ZIP, vec![bench_cross::host_pkg()])
}
