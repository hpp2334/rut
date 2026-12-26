//! The `myhost` test fixture's harness: the source zip (packed from
//! `tests/data/myhost` through the one packer) and the bodies of its
//! host rows.

use std::sync::OnceLock;

use rut_vm::interp::{HostPkg, Vm};
use rut_vm::OpaqueRef;

/// The fixture's SOURCE ZIP bytes — `tests/data/myhost` through the
/// one packer ([`rut_native::pack_dir`]), parked in a static and
/// borrowed `&'static` ([`rut_driver::Package::zip`]'s lifetime).
pub fn zip() -> &'static [u8] {
    static ZIP: OnceLock<Vec<u8>> = OnceLock::new();
    ZIP.get_or_init(|| {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/myhost");
        rut_native::pack_dir(&dir).expect("pack the myhost fixture")
    })
    .as_slice()
}

/// Build `myhost`'s host pkg: `legacy_ping() -> bool` (answers `true`),
/// `net::connect(url: str) -> opaque` (answers the url as a host
/// string) and `net::tls::handshake(c: opaque) -> opaque` (answers its
/// argument — the handshake is the identity).
fn host_pkg() -> HostPkg {
    let mut pkg = HostPkg::new("myhost");
    // the root's own flat row (`myhost::legacy_ping` at the install)
    pkg.register::<_, (), bool, _>("legacy_ping", |_vm: &mut Vm| true);
    // the tree's first level (`myhost::net::connect`)
    pkg.register::<_, (&str,), OpaqueRef, _>("net::connect", |vm: &mut Vm, url: &str| {
        vm.alloc_opaque_str(url.to_string())
    });
    // the tree's second level (`myhost::net::tls::handshake`)
    pkg.register::<_, (OpaqueRef,), OpaqueRef, _>(
        "net::tls::handshake",
        |_vm: &mut Vm, c: OpaqueRef| c,
    );
    pkg.build()
}

/// The package as the harness hands it over — BOTH halves: the zip and
/// the three rows' bodies.
pub fn pkg() -> rut_driver::Package {
    rut_driver::Package::with_hosts(zip(), vec![host_pkg()])
}
