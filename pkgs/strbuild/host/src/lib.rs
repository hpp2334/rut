//! The `strbuild` package's crate — the package's one door to a Rust
//! host: the source zip ([`ZIP`]) and the fold door ([`pkg`]), carrying
//! the string builder's five bodies.

mod strbuild;

/// The package's source zip — byte-identical to `rut pack
/// pkgs/strbuild/rut`.
pub const ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pkg.zip"));

/// The package as its crate hands it over — BOTH halves: the zip and
/// the builder's bodies.
pub fn pkg() -> rut_driver::Package {
    rut_driver::Package::with_hosts(ZIP, vec![strbuild::host_pkg()])
}
