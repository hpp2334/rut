//! The two-half package door — [`rut_driver::Package`],
//! `SessionBuilder::package`, `rut_native::pack_dir`. The law's slice:
//! a package value carries BOTH halves (the source zip + the bodies of
//! the package's own host rows), and folding it into a run is a
//! LIBRARY mount (the zip through the one load door; the root never
//! claims the entrypoint; first-mount-wins by name — the bundles'
//! mounts came first, so the program's own closure outranks a linked
//! package) plus the body install beside the `.host(..)` offers. The
//! fixture is `tests/data/weak_host` (one row, `make_box(n: i64) ->
//! opaque`); its zip comes from `rut_native::pack_dir` — the one
//! packer — parked in a static and borrowed `&'static` for the test
//! (a package crate's build embeds the same bytes).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;

use rut_vm::interp::Vm;
use rut_vm::OpaqueRef;

/// The fixture's SOURCE ZIP bytes — `tests/data/weak_host` through the
/// one packer ([`rut_native::pack_dir`]), parked in a static and
/// borrowed `&'static` ([`rut_driver::Package::zip`]'s lifetime).
fn weak_host_zip() -> &'static [u8] {
    static ZIP: OnceLock<Vec<u8>> = OnceLock::new();
    ZIP.get_or_init(|| {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/weak_host");
        rut_native::pack_dir(&dir).expect("pack the weak_host fixture")
    })
    .as_slice()
}

/// The observation channel — the calls `make_box`'s body saw.
type Calls = Rc<RefCell<Vec<i64>>>;

struct Stamp;

/// The `weak_host` bodies: `make_box` records its argument (the
/// observation channel) and answers a host box — the shape weak.rs
/// binds.
fn make_box_hosts(calls: Calls) -> rut_vm::HostPkg {
    let mut pkg = rut_vm::HostPkg::new("weak_host");
    pkg.register::<_, (i64,), OpaqueRef, _>(
        ("index.rut", "make_box"),
        move |vm: &mut rut_vm::interp::Vm, n: i64| {
            calls.borrow_mut().push(n);
            let b = rut_vm::Opaque::alloc(vm, Stamp)?;
            Ok(b.handle().clone())
        },
    );
    pkg.build()
}

/// The app bundle: `main` imports the package's row and calls it.
fn make_box_app() -> rut_driver::Bundle {
    rut_driver::BundleBuilder::module(
        "app_main",
        r#"
import { make_box } from "weak_host";
offer function main() -> i32 {
    let b = make_box(41);
    return 42;
}
"#,
    )
    .manifest(rut_driver::Manifest::lib("app_main", &["weak_host"]))
    .build()
}

// ---- both halves fold ---------------------------------------------------

#[test]
fn a_package_folds_both_halves() {
    let calls: Calls = Rc::new(RefCell::new(Vec::new()));
    let compiled = rut_driver::Session::builder()
        .bundle(make_box_app())
        .package(rut_driver::Package::with_hosts(
            weak_host_zip(),
            vec![make_box_hosts(calls.clone())],
        ))
        .build()
        .compile()
        .expect("the package folds: both halves");
    assert!(
        compiled.graph.diags.is_empty(),
        "unexpected diags: {:?}",
        compiled.graph.diags
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 42);
    assert_eq!(
        calls.borrow().as_slice(),
        &[41],
        "the call answered through the body"
    );
}

// ---- a package is a library ----------------------------------------------

#[test]
fn a_package_never_claims_the_entrypoint() {
    // the package alone: its zip stages a ROOTED bundle, but the fold
    // drops the root — no entrypoint is the loud refusal
    let err = rut_driver::Session::builder()
        .package(rut_driver::Package::source(weak_host_zip()))
        .build()
        .compile()
        .expect_err("a package never claims the entrypoint");
    assert!(
        err.msg.contains("no entrypoint"),
        "the refusal names the missing entrypoint: {}",
        err.msg
    );
}

#[test]
fn the_programs_own_closure_outranks_a_package() {
    // the bundle carries `weak_host` with export A (`answer`); the
    // package carries the fixture's `weak_host` with export B
    // (`make_box` only). The bundles mounted first (at `.bundle(..)`),
    // so first-wins keeps A: the program compiles against A — an
    // `answer` call resolves and answers 41 (against B it would
    // diagnose: B exports nothing named `answer`).
    let app = rut_driver::BundleBuilder::module(
        "app_main",
        r#"
import { answer } from "weak_host";
offer function main() -> i32 {
    return answer();
}
"#,
    )
    .manifest(rut_driver::Manifest::lib("app_main", &["weak_host"]))
    .pkg(
        rut_driver::Pkg::builder(
            "weak_host",
            "export function answer() -> i32 { return 41; }\n",
        )
        .build(),
    )
    .build();
    let compiled = rut_driver::Session::builder()
        .bundle(app)
        .package(rut_driver::Package::source(weak_host_zip()))
        .build()
        .compile()
        .expect("the bundle's own weak_host won");
    assert!(
        compiled.graph.diags.is_empty(),
        "unexpected diags: {:?}",
        compiled.graph.diags
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 41);
}

// ---- the halves stay separately reachable ---------------------------------

#[test]
fn the_bodies_alone_install_inert() {
    // the CLI lane: a blanket install of the linked package's bodies —
    // a scope the program does not mount merges inert
    // (`install_host_pkg`'s asymmetric contract). The chain spells the
    // loop verbatim.
    let p = rut_driver::Package::with_hosts(
        weak_host_zip(),
        vec![make_box_hosts(Rc::new(RefCell::new(Vec::new())))],
    );
    let mut chain = rut_driver::Session::builder().bundle(app_without_the_package());
    for h in p.hosts {
        chain = chain.host(h);
    }
    let compiled = chain.build().compile().expect("the bodies install inert");
    assert!(
        compiled.graph.diags.is_empty(),
        "unexpected diags: {:?}",
        compiled.graph.diags
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 7);
}

/// A program that never mounts the package — no `weak_host` import, no
/// dep row (the mount table holds only the auto-offered `builtin`).
fn app_without_the_package() -> rut_driver::Bundle {
    rut_driver::BundleBuilder::module("app_main", "offer function main() -> i32 { return 7; }\n")
        .build()
}

// ---- the loud zip ---------------------------------------------------------

#[test]
fn a_zip_that_does_not_parse_is_the_loud_error() {
    let p = rut_driver::Package::source(b"nope");
    // the source half through the load door refuses
    assert!(p.bundle().is_err(), "bytes that do not parse are the error");
    // and the fold refuses the same way
    let err = rut_driver::Session::builder()
        .bundle(make_box_app())
        .package(p)
        .build()
        .compile()
        .expect_err("bytes that do not parse are the loud error");
    assert!(!err.msg.is_empty(), "{}", err.msg);
}
