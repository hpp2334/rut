//! The `futures` package's crate — the package's one door to a Rust
//! host: the source zip ([`ZIP`]) and the fold door ([`pkg`]). The
//! package declares no host rows (the parked-stack law: the launcher is
//! the engine's own capability, behind `builtin`'s gated intrinsics),
//! so the door answers the zip with no bodies.

/// The package's source zip — byte-identical to `rut pack
/// pkgs/futures/rut`.
pub const ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pkg.zip"));

/// The package as its crate hands it over — the zip; the package
/// declares no host rows, so there are no bodies to install.
pub fn pkg() -> rut_driver::Package {
    rut_driver::Package::source(ZIP)
}
