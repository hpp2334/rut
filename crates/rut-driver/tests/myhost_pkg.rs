//! The `myhost` fixture's provider rows: the package composes, its
//! `legacy_ping()` answers `true` through the provider policy, and the
//! provider targets are exposed on the compiled run.

mod common;
use common as rut_vm;

use rut_vm::interp::Vm;

#[test]
fn legacy_ping_answers_true_through_a_probe() {
    let app = rut_driver::BundleBuilder::module(
        "app",
        r#"
import { legacy_ping } from "myhost";
offer function main() -> int32 {
    if (legacy_ping()) { return 1; }
    return 0;
}
"#,
    )
    .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
    .build();
    let fixture = common::fixture_pkgs("myhost");
    let mut bundle = rut_driver::Bundle::builder().root("app");
    for p in app.pkgs().iter().chain(fixture.iter()) {
        bundle = bundle.pkg(p.clone());
    }
    let compiled = rut_driver::Session::builder()
        .bundle(bundle.build())
        .build()
        .compile()
        .expect("the fixture composes");
    assert!(
        compiled.diags().is_empty(),
        "unexpected diags: {:?}",
        compiled.diags()
    );
    assert!(
        compiled
            .provider_targets()
            .iter()
            .any(|t| t.package_name == "myhost"),
        "the fixture's provider targets answer: {:?}",
        compiled.provider_targets()
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .policy(rut_host::ProviderPolicy::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 1);
}
