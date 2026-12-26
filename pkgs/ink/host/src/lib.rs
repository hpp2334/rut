//! The `ink` package's crate — the package's one door to a Rust host:
//! the source zip ([`ZIP`]) and the fold door ([`pkg`]), carrying the
//! logger's two bodies. A body that needs embedder state takes it as
//! [`pkg`]'s argument (the message sink).

mod ink;

/// The package's source zip — byte-identical to `rut pack pkgs/ink/rut`.
pub const ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pkg.zip"));

/// The package as its crate hands it over — BOTH halves: the zip and
/// the logger's bodies, routed to `sink`.
pub fn pkg<F: FnMut(&str) + 'static>(sink: F) -> rut_driver::Package {
    rut_driver::Package::with_hosts(ZIP, vec![ink::host_pkg(sink)])
}
