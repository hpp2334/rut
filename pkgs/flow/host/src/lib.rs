//! The `flow` package's crate — the package's one door to a Rust host:
//! the source zip ([`ZIP`]) and the fold door ([`pkg`]). A pure-rut
//! package: no host rows, so no bodies.

/// The package's source zip — byte-identical to `rut pack pkgs/flow/rut`.
pub const ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pkg.zip"));

/// The package as its crate hands it over: the zip, no bodies —
/// a pure-rut package.
pub fn pkg() -> rut_driver::Package {
    rut_driver::Package::source(ZIP)
}
