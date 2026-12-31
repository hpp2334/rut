//! The package door — [`rut_driver::Package`], `SessionBuilder::package`,
//! `rut_native::pack_dir`: a package value carries its source zip; folding
//! it into a run is a LIBRARY mount (the root never claims the entrypoint;
//! first-mount-wins by name) and provider rows travel inside the zip.

mod common;
use common as rut_vm;
use std::sync::OnceLock;

use rut_vm::interp::Vm;

fn weak_host_zip() -> &'static [u8] {
    static ZIP: OnceLock<Vec<u8>> = OnceLock::new();
    ZIP.get_or_init(|| {
        let dir = rut_testkit::fixture_package_dir("weak_host");
        rut_native::pack_dir(&dir).expect("pack the weak_host fixture")
    })
    .as_slice()
}

/// The app bundle: `main` imports the fixture's rows and calls them.
fn make_box_app() -> rut_driver::Bundle {
    rut_driver::BundleBuilder::module(
        "app_main",
        r#"
import { make_box, effect } from "weak_host";
offer function main() -> int32 {
    let b = make_box(41);
    let got = effect();
    if (got != 41) { return 1; }
    return 42;
}
"#,
    )
    .manifest(rut_driver::Manifest::lib("app_main", &["weak_host"]))
    .build()
}

#[test]
fn a_package_folds_its_source_and_provider_rows() {
    let compiled = rut_driver::Session::builder()
        .bundle(make_box_app())
        .package(rut_driver::Package::source(weak_host_zip()))
        .build()
        .compile()
        .expect("the package folds");
    assert!(
        compiled.diags().is_empty(),
        "unexpected diags: {:?}",
        compiled.diags()
    );
    let policy = rut_host::ProviderPolicy::new();
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .policy(policy)
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 42);
}

#[test]
fn a_package_never_claims_the_entrypoint() {
    let err = rut_driver::Session::builder()
        .package(rut_driver::Package::source(weak_host_zip()))
        .build()
        .compile()
        .expect_err("a package never claims the entrypoint");
    assert!(
        err.message.contains("no entrypoint"),
        "the refusal names the missing entrypoint: {}",
        err.message
    );
}

#[test]
fn the_programs_own_closure_outranks_a_package() {
    let app = rut_driver::BundleBuilder::module(
        "app_main",
        r#"
import { answer } from "weak_host";
offer function main() -> int32 {
    return answer();
}
"#,
    )
    .manifest(rut_driver::Manifest::lib("app_main", &["weak_host"]))
    .pkg(
        rut_driver::Pkg::builder(
            "weak_host",
            "export function answer() -> int32 { return 41; }\n",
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
        compiled.diags().is_empty(),
        "unexpected diags: {:?}",
        compiled.diags()
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 41);
}

#[test]
fn a_zip_that_does_not_parse_is_the_loud_error() {
    let p = rut_driver::Package::source(b"nope");
    assert!(p.bundle().is_err(), "bytes that do not parse are the error");
    let err = rut_driver::Session::builder()
        .bundle(make_box_app())
        .package(p)
        .build()
        .compile()
        .expect_err("bytes that do not parse are the loud error");
    assert!(!err.message.is_empty(), "{}", err.message);
}
