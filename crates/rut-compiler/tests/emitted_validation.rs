//! Emitted-wasm validation is a test-lane responsibility: the compiler
//! produces `Emitted` without validating its own bytes, engines validate at
//! boot, and this lane pins the encoded guest against the one validator.

mod common;
use common::TestPkg;
use rut_compiler::{Compilation, Emitted, Spec};

fn key(name: &str) -> Spec {
    Spec::new(name, 0)
}

fn validate(emitted: &Emitted) {
    rut_wasmcheck::validate_guest(
        &emitted.module,
        rut_wasmcheck::GuestExpectations::new(emitted.static_end, emitted.table_size)
            .require_static_header(),
    )
    .expect("emitted guest passes the one guest validator");
}

fn emit_ok(compiled: &Compilation) -> Emitted {
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    compiled.emit_wasm().expect("the clean program emits")
}

#[test]
fn a_clean_single_module_guest_validates() {
    let pkg = TestPkg::new(
        "app",
        0,
        "offer function main() -> int64 {\n    return 40 + 2;\n}\n",
    );
    let compiled = common::compile(&[pkg], &key("app"));
    let emitted = emit_ok(&compiled);
    validate(&emitted);
    assert_eq!(emitted.offers.len(), 1);
}

#[test]
fn a_multi_module_async_host_row_guest_validates() {
    let root = "\
import * as child from \"@/child\";
export host function ping(x: int64) -> int64;
export async function job() -> int64 {
    return child::value();
}
offer function main() -> int64 {
    return ping(child::value());
}
";
    let mut app = TestPkg::new("app", 0, root);
    app = app.with_file(
        "child.rut",
        "export function value() -> int64 {\n    return 2;\n}\n",
    );
    let compiled = common::compile(&[app], &key("app"));
    let emitted = emit_ok(&compiled);
    validate(&emitted);
    assert_eq!(emitted.host_demands.len(), 1);
    assert_eq!(emitted.host_demands[0].leaf, "ping");
}

#[test]
fn a_generic_and_interface_guest_validates() {
    let src = "\
interface I { function m(self) -> int32; }
struct S implement I {
    x: int32;
    public function m(self) -> int32 { return self.x; }
}
function id<T>(v: T) -> T { return v; }
offer function main() -> int32 {
    let a: I = S { x: 3 };
    return id(a.m());
}
";
    let pkg = TestPkg::new("app", 0, src);
    let compiled = common::compile(&[pkg], &key("app"));
    let emitted = emit_ok(&compiled);
    validate(&emitted);
}
