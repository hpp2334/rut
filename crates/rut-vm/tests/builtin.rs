//! The engine-owned builtin rows' tests: the pre-bound `builtin`
//! scope. Weak laws are pinned at the public language door in
//! `crates/rut-driver/tests/weak.rs` and `core_package.rs`.

use rut_vm::interp::{ExpectedHostFns, HostRegistry};

/// The `builtin` scope is seeded by the VM and pre-bound: an embedder's
/// empty surface does not make it a "surface lie".
#[test]
fn the_builtin_scope_is_pre_bound() {
    let hosts = HostRegistry::new();
    hosts.verify_against(&ExpectedHostFns::new());
}
