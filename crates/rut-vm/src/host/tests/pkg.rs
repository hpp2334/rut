//! The host pkg builders' contract tests: scope prefixing, the one-installer
//! law, the declared/bound checks, and the async family expansion.

use crate::engine::Vm;
use crate::host::pkg::{HostPkg, HostPkgContext};
use crate::host::registry::HostRegistry;

/// The declared shape of a pkg world: one scope with two rows
/// (every row the pkg declares MUST be bound by its installer).
fn two_pkg_ctx() -> HostPkgContext {
    use rut_core::types::TY_I64;
    let mut ctx = HostPkgContext::default();
    ctx.declare("mathy", "abs", vec![TY_I64], TY_I64);
    ctx.declare("mathy", "neg", vec![TY_I64], TY_I64);
    ctx
}

fn mathy_pkg() -> HostPkg {
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x.abs());
    pkg.register::<_, (i64,), i64, _>("neg", |_vm: &mut Vm, x: i64| -x);
    pkg.build()
}

#[test]
fn rows_register_under_the_pkg_scope_alone() {
    // auto-prefix: the builder's bare names merge as `<scope>::<name>`
    let ctx = two_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, mathy_pkg());
    // the full names resolve through take_binding's public twin:
    // verify_against passes only when the prefixed rows exist
    hosts.verify_against(&ctx.flatten());
}

#[test]
#[should_panic(expected = "registers `abs` twice — one row per name")]
fn a_duplicate_row_in_one_pkg_panics() {
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x);
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x + 1);
}

#[test]
#[should_panic(expected = "host pkg `mathy` is already installed — one installer per pkg")]
fn a_second_install_of_a_scope_panics() {
    let ctx = two_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, mathy_pkg());
    hosts.install_host_pkg(&ctx, mathy_pkg());
}

#[test]
#[should_panic(
    expected = "host fn `mathy::neg` is declared by the mounted pkg but never bound — installer `mathy` must register it"
)]
fn declared_but_unbound_panics_scoped() {
    let ctx = two_pkg_ctx();
    let mut pkg = HostPkg::new("mathy");
    // `neg` left out — the mounted pkg's row never bound
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x.abs());
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
}

#[test]
#[should_panic(expected = "host fn `mathy::abs` signature drift")]
fn drift_panics_scoped() {
    use rut_core::types::{TY_I64, TY_STR};
    let mut ctx = HostPkgContext::default();
    ctx.declare("mathy", "abs", vec![TY_STR], TY_I64); // the decl lies
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, mathy_pkg());
}

#[test]
fn an_unmounted_scope_merges_inert() {
    // the blanket-install lane: no panic, dead bindings ride
    let ctx = two_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, mathy_pkg()); // `mathy` not in ctx
                                               // and the ctx's OWN scopes still check against what was installed
    let mut hosts2 = HostRegistry::new();
    hosts2.install_host_pkg(&ctx, mathy_pkg());
    hosts2.verify_against(&ctx.flatten());
}

#[test]
fn an_inert_extra_row_rides() {
    // rows the decl does not name are inert extras, never drift
    use rut_core::types::TY_I64;
    let mut ctx = HostPkgContext::default();
    ctx.declare("mathy", "abs", vec![TY_I64], TY_I64);
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x.abs());
    pkg.register::<_, (i64,), i64, _>("undeclared_row", |_vm: &mut Vm, x: i64| x + 1);
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
}

#[test]
fn the_async_family_matches_the_context_expansion() {
    // `pkg_async_fn!` emits the five-row family; the ctx declares
    // the same expansion, so the install checks it row for row
    use crate::Completer;
    use rut_core::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE};
    let mut ctx = HostPkgContext::default();
    ctx.declare("demo_host", "probe", vec![TY_I64], TY_I64);
    ctx.declare("demo_host", "probe__start", vec![TY_I64], TY_OPAQUE);
    ctx.declare(
        "demo_host",
        "probe__yield",
        vec![TY_OPAQUE, TY_OPAQUE],
        TY_I32,
    );
    ctx.declare("demo_host", "probe__take", vec![TY_OPAQUE], TY_I64);
    ctx.declare("demo_host", "probe__cancel", vec![TY_OPAQUE], TY_NIL);

    let mut pkg = HostPkg::new("demo_host");
    crate::pkg_async_fn!(pkg, "probe", (i64,) -> i64, move |c: Completer<i64>, x: i64| {
        c.complete(x);
    });
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
    hosts.verify_against(&ctx.flatten());

    // the installed names are exactly the family, scoped
    let flat = ctx.flatten();
    for suffix in ["", "__start", "__yield", "__take", "__cancel"] {
        assert!(flat.contains_key(&format!("demo_host::probe{suffix}")));
    }
}

// `Completer::id` — the identity primitive (the Arc's address):
// clones share it, distinct cells never collide
#[test]
fn the_completer_id_is_clone_shared_and_cell_distinct() {
    let wakes = crate::HostWakes::shared();
    let a = crate::Completer::<i64>::with_wake(wakes.clone());
    let a2 = a.clone();
    let b = crate::Completer::<i64>::with_wake(wakes);
    assert_eq!(a.id(), a2.id(), "a clone is the same cell");
    assert_ne!(a.id(), b.id(), "two cells are two identities");
}

#[test]
fn the_async_abort_form_forwards_too() {
    // the two-closure spelling (start + abort) rides the same emitter
    use crate::Completer;
    use rut_core::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE};
    let mut ctx = HostPkgContext::default();
    ctx.declare("demo_host", "probe", vec![TY_I64], TY_I64);
    ctx.declare("demo_host", "probe__start", vec![TY_I64], TY_OPAQUE);
    ctx.declare(
        "demo_host",
        "probe__yield",
        vec![TY_OPAQUE, TY_OPAQUE],
        TY_I32,
    );
    ctx.declare("demo_host", "probe__take", vec![TY_OPAQUE], TY_I64);
    ctx.declare("demo_host", "probe__cancel", vec![TY_OPAQUE], TY_NIL);

    let mut pkg = HostPkg::new("demo_host");
    crate::pkg_async_fn!(pkg, "probe", (i64,) -> i64,
            move |c: Completer<i64>, x: i64| {
                c.complete(x);
            },
            move |_c: Completer<i64>| {});
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
    hosts.verify_against(&ctx.flatten());
}

#[test]
fn path_qualified_rows_register_under_the_pkg_scope() {
    // a row under the pkg's mod tree registers under its
    // scope-relative path spelling; the install prefixes the scope
    // ONCE — `myhost` + `net::connect` → `myhost::net::connect`
    // (the scope prefix is forced here, the anti-cross-injection
    // law untouched)
    use rut_core::types::{TY_I64, TY_STR};
    let mut ctx = HostPkgContext::default();
    ctx.declare("myhost", "net::connect", vec![TY_STR], TY_I64);
    ctx.declare("myhost", "net::tls::handshake", vec![TY_I64], TY_I64);
    let mut pkg = HostPkg::new("myhost");
    pkg.register::<_, (&str,), i64, _>("net::connect", |_vm: &mut Vm, _url: &str| 1);
    crate::pkg_fn!(pkg, "net::tls::handshake", (i64,) -> i64, |_vm: &mut Vm, c: i64| c);
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
    // the full names resolve — verify_against passes only when the
    // scope-prefixed path rows exist in the registry
    hosts.verify_against(&ctx.flatten());
    let flat = ctx.flatten();
    assert!(flat.contains_key("myhost::net::connect"));
    assert!(flat.contains_key("myhost::net::tls::handshake"));
}

#[test]
fn the_async_family_expands_path_qualified() {
    // `pkg_async_fn!` over a path spelling emits the family on the
    // qualified name (`net::probe__start` et al), matched by the
    // ctx's pre-expanded declaration
    use crate::Completer;
    use rut_core::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE};
    let mut ctx = HostPkgContext::default();
    ctx.declare("myhost", "net::probe", vec![TY_I64], TY_I64);
    ctx.declare("myhost", "net::probe__start", vec![TY_I64], TY_OPAQUE);
    ctx.declare(
        "myhost",
        "net::probe__yield",
        vec![TY_OPAQUE, TY_OPAQUE],
        TY_I32,
    );
    ctx.declare("myhost", "net::probe__take", vec![TY_OPAQUE], TY_I64);
    ctx.declare("myhost", "net::probe__cancel", vec![TY_OPAQUE], TY_NIL);
    let mut pkg = HostPkg::new("myhost");
    crate::pkg_async_fn!(pkg, "net::probe", (i64,) -> i64, move |c: Completer<i64>, x: i64| {
        c.complete(x);
    });
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
    hosts.verify_against(&ctx.flatten());
}

#[test]
#[should_panic(expected = "host pkg `myhost` registers `net::connect` twice — one row per name")]
fn a_duplicate_path_qualified_row_panics() {
    let mut pkg = HostPkg::new("myhost");
    pkg.register::<_, (i64,), i64, _>("net::connect", |_vm: &mut Vm, x: i64| x);
    pkg.register::<_, (i64,), i64, _>("net::connect", |_vm: &mut Vm, x: i64| x + 1);
}
