//! The `myhost` fixture's bodies' pin: `pkg()` folds (the install
//! passes — every declared row bound), and the flat root row answers
//! through a probe. In-memory worlds only, no scratch directory.

mod common;

use rut_vm::interp::{HostRegistry, Vm};

/// the declared world: the fixture's own zip — the rows snapshot the
/// installs answer to
fn myhost_world() -> rut_driver::Bundle {
    let mut program = rut_driver::Bundle::builder();
    for p in rut_driver::Bundle::parse(common::myhost::zip())
        .expect("the fixture's zip parses")
        .pkgs()
    {
        program = program.pkg(p.clone());
    }
    program.build()
}

/// the install passes: every row the fixture's source declares has a
/// body — `verify_against` panics on the one that doesn't
#[test]
fn every_declared_row_binds() {
    let plan = myhost_world().host_plan();
    let ctx = plan.context();
    let mut hosts = HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in common::myhost::pkg().hosts {
        plan.install_pkg(&mut hosts, &ctx, h);
    }
    hosts.verify_against(&ctx.flatten()); // panics on drift
}

/// the probe: `legacy_ping()` answers `true` through a compiled run
#[test]
fn legacy_ping_answers_true_through_a_probe() {
    let app = rut_driver::BundleBuilder::module(
        "app",
        r#"
import { legacy_ping } from "myhost";
offer function main() -> i32 {
    if (legacy_ping()) { return 1; }
    return 0;
}
"#,
    )
    .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
    .build();
    let compiled = rut_driver::Session::builder()
        .bundle(app)
        .package(common::myhost::pkg())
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
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 1);
}
