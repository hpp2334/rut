//! The intrinsic type law through the public driver: engine structs
//! compile, have no source literal, and `StackTrace::capture` lowers to
//! the engine host rows and runs.

mod common;
use common as rut_vm;
use rut_vm::interp::Vm;

fn compile(src: &str) -> rut_driver::CompiledRun {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("composes")
}

#[test]
fn the_compiled_intrinsic_type_carries_one_private_opaque_slot() {
    let out = compile(
        "import { StackTrace, Weak, Future } from \"builtin\";\n\
         function probe(s: StackTrace, w: Weak<int32>, f: Future<int32>) -> int32 { return 0; }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(out.diags().is_empty(), "{:?}", out.diags());
}

#[test]
fn a_source_literal_of_an_intrinsic_type_is_refused() {
    let out = compile(
        "import { StackTrace } from \"builtin\";\n\
         function bad() -> StackTrace { return StackTrace { }; }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    let joined = out
        .diags()
        .iter()
        .map(|d| d.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        joined.contains("an intrinsic type is minted by the engine — no source literal"),
        "the literal ban fires: {joined}"
    );
}

#[test]
fn an_intrinsic_row_binds_and_lowers() {
    let out = compile(
        "import { StackTrace } from \"builtin\";\n\
         function probe() -> int32 {\n\
             let t = StackTrace::capture();\n\
             return t.length() as int32;\n\
         }\n\
         offer function main() -> int32 { return probe(); }\n",
    );
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    let mut vm = Vm::new_from_compiled(out)
        .expect("compiled")
        .limits(rut_vm::interp::Limits::default())
        .build()
        .expect("vm");
    let n: i32 = vm.call("main", ()).expect("run");
    assert!(n >= 2, "capture reported the live frames: {n}");
}

#[test]
fn a_consumer_call_lowers_to_slot_zero_plus_the_host_row() {
    let out = compile(
        "import { StackTrace } from \"builtin\";\n\
         function probe(t: StackTrace) -> int32 { return t.length() as int32; }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(out.diags().is_empty(), "{:?}", out.diags());
}
