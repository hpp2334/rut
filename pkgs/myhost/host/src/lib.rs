//! The `myhost` package's crate — the package's one door to a Rust
//! host: the source zip ([`ZIP`]) and the fold door ([`pkg`]), carrying
//! the namespace shape's three bodies.

mod bodies;

/// The package's source zip — byte-identical to `rut pack
/// pkgs/myhost/rut`.
pub const ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pkg.zip"));

/// The package as its crate hands it over — BOTH halves: the zip and
/// the three rows' bodies.
pub fn pkg() -> rut_driver::Package {
    rut_driver::Package::with_hosts(ZIP, vec![bodies::host_pkg()])
}
