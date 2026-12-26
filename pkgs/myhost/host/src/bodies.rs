//! The `myhost` namespace shape's bodies: one flat row (the root's
//! own) and the two rows the `mod net` tree declares, registered under
//! scope-relative path spellings — bare (`"legacy_ping"`) or path
//! qualified (`"net::connect"`, `"net::tls::handshake"`); the scope
//! (`myhost`) prefixes ONCE, at the install. The rows ride
//! `pkgs/myhost/rut`'s own module tree (`export host fn` stubs).

use rut_vm::interp::{HostPkg, Vm};
use rut_vm::OpaqueRef;

/// Build `myhost`'s host pkg: `legacy_ping() -> bool` (answers `true`),
/// `net::connect(url: str) -> opaque` (answers the url as a host
/// string) and `net::tls::handshake(c: opaque) -> opaque` (answers its
/// argument — the handshake is the identity).
pub(crate) fn host_pkg() -> HostPkg {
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
