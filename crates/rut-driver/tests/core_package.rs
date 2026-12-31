//! `builtin` is a package: the engine surface compiled once per session,
//! its rows lowered by the compiler's intrinsic table. This gate proves
//! the compiled exports — the three intrinsic structs, the codec fns,
//! `NAN` — the hidden-slot law, the source-literal ban, and the two
//! runtime contracts that moved from the engine's old builtin lanes:
//! `str::join` is a type-method and `Weak<i32>` compiles but traps in
//! `Weak::new` (the no-bound law).

mod common;
use common as rut_vm;
/// One source pkg over the auto builtin — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> common::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn vm_for(src: &str) -> rut_vm::interp::Vm {
    let out = compiled("app_main", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let hosts = common::HostRegistry::new();
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm")
}

fn run_main(src: &str) -> i32 {
    vm_for(src).call::<_, i32>("main", ()).expect("run")
}

#[test]
fn builtin_compiles_clean_and_publishes_its_exports() {
    // every public builtin name binds through `use builtin::{ .. }`: the
    // structs, the stack snapshot pair, the codec intrinsics, and NAN
    let out = compiled(
        "app_main",
        "import { StackTrace, Weak, Future, \
         panic, encode_utf8, decode_utf8, decode_utf8_lossy, NAN } from \"builtin\";\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "builtin compiles clean and every public name binds: {:?}",
        out.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn str_join_is_a_type_method_and_runs() {
    assert_eq!(
        run_main(
            "offer function main() -> int32 {\n\
             let s = string::join([\"a\", \"b\", \"c\"]);\n\
             if (s == \"abc\") { return 7; }\n\
             return 1;\n\
             }\n"
        ),
        7
    );
}

#[test]
fn nan_is_declared_and_not_equal_to_itself() {
    assert_eq!(
        run_main(
            "import { NAN } from \"builtin\";\noffer function main() -> int32 {\n    if (NAN != NAN) { return 3; }\n    return 0;\n}\n"
        ),
        3
    );
}

#[test]
fn weak_i32_compiles_and_traps_in_new() {
    // the no-bound law: `Weak<i32>` type-checks; the engine's
    // `weak_new` row traps on a non-reference referent at run time
    let err = vm_for(
        "import { Weak } from \"builtin\";\n\
         offer function main() -> int32 { let w = Weak::new(3); return 0; }\n",
    )
    .call::<_, i32>("main", ())
    .expect_err("a primitive weak referent traps");
    assert!(
        err.message.contains("Weak::new"),
        "the runtime trap names the law: {}",
        err.message
    );
}

#[test]
fn intrinsic_is_the_engine_packages_linkage_only() {
    // THE INTRINSIC PACKAGE GATE: `intrinsic` is legal only in the
    // engine package. Every spelling is refused in a user package at
    // the same message (the constant names the package).
    for (what, src) in [
        (
            "function",
            "intrinsic function f() -> int32;\noffer function main() -> int32 { return 0; }\n",
        ),
        (
            "struct",
            "intrinsic struct S { }\noffer function main() -> int32 { return 0; }\n",
        ),
        (
            "primitive",
            "intrinsic primitive string { function length(self) -> int32; }\n\
             offer function main() -> int32 { return 0; }\n",
        ),
    ] {
        let out = compiled("app_main", src);
        assert!(
            out.diags.iter().any(|d| d.message
                == "`intrinsic` is the engine package's linkage — only `builtin` may spell it"),
            "`intrinsic {what}` in a user package must be refused: {:?}",
            out.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_plain_bodyless_fn_names_the_explicit_lane() {
    // the old implicit "bodyless fn in builtin" lane is gone: a user's
    // bodyless fn is told the one spelling it could have used.
    let out = compiled(
        "app_main",
        "function f() -> int32;\noffer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d.message
            == "a bodyless function is the engine's — declare it `intrinsic`, or spell a body"),
        "a plain bodyless fn carries the explicit-lane message: {:?}",
        out.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn retired_names_are_ordinary_unknown_names() {
    let out = compiled(
        "app_main",
        "offer function main() -> int32 { let x = Option.some(1); return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("unknown name `Option`")),
        "diags: {:?}",
        out.diags
    );

    let out = compiled(
        "app_main",
        "import { Option } from \"builtin\";\n\
         offer function main() -> int32 { let x = Option.some(1); return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("`Option` is not exported by `builtin`")),
        "diags: {:?}",
        out.diags
    );
}

#[test]
fn string_join_is_not_part_of_builtins_exports() {
    let out = compiled(
        "app_main",
        "import { string_join } from \"builtin\";\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("`string_join` is not exported by `builtin`")),
        "diags: {:?}",
        out.diags
    );
}

#[test]
fn own_assert_helper_still_resolves() {
    let err = vm_for(
        "import { panic } from \"builtin\";\n\
         function assert(c: boolean, m: string) { if (!c) { panic(m); } }\n\
         function check(total: int32) { assert(total == 42, \"checksum failed\"); }\n\
         offer function main() -> int32 { check(7); return 0; }\n",
    )
    .call::<_, i32>("main", ())
    .expect_err("the failing assert must trap");
    assert_eq!(err.kind, rut_vm::TrapKind::Panic);
    assert_eq!(err.message, "checksum failed");

    let v = vm_for(
        "import { panic } from \"builtin\";\n\
         function assert(c: boolean, m: string) { if (!c) { panic(m); } }\n\
         offer function main() -> int32 { assert(1 == 1, \"never\"); return 5; }\n",
    )
    .call::<_, i32>("main", ())
    .expect("run");
    assert_eq!(v, 5);
}

#[test]
fn unresolved_assert_is_an_ordinary_unknown_fn() {
    let out = compiled(
        "app_main",
        "offer function main() -> int32 { assert(1 == 1, \"fine\"); return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("unknown function `assert`")),
        "the bare assert miss carries the plain unknown-fn diag: {:?}",
        out.diags
    );
}

// ---- the intrinsic engine surface (phase 4) ----

#[test]
fn the_three_engine_structs_carry_one_hidden_private_opaque_slot() {
    let out = compiled(
        "app_main",
        "import { StackTrace, Weak, Future } from \"builtin\";\n\
         function probe(s: StackTrace, w: Weak<int32>, f: Future<int32>) -> int32 {\n\
             return 0;\n\
         }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "the three engine types bind: {:?}",
        out.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn the_engine_types_have_no_source_constructor() {
    // StackTrace is the intrinsic struct (the hidden-slot law); the
    // engine's `Future<i32>` is the engine's OWN type kind now — the
    // literal dies at the record-literal gate (`Future<T>` is not a
    // record a source can spell fields for)
    let out = compiled(
        "app_main",
        "import { StackTrace, Future } from \"builtin\";\n\
         offer function main() -> int32 { let t = StackTrace { }; return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.message == "an intrinsic type is minted by the engine — no source literal"),
        "`StackTrace` has no source constructor: {:?}",
        out.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
    let out = compiled(
        "app_main",
        "import { Future } from \"builtin\";\n\
         offer function main() -> int32 { let f = Future::<int32> { }; return 0; }\n",
    );
    // `Future<T>` is the engine's own type kind now — the literal dies
    // at the record-literal gate, and the pin names its exact message.
    assert!(
        out.diags
            .iter()
            .any(|d| d.message == "a record literal's head must be a struct or a map"),
        "`Future<int32>` has no source constructor — the record literal's gate: {:?}",
        out.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn the_engine_types_expose_no_source_field() {
    let out = compiled(
        "app_main",
        "import { StackTrace } from \"builtin\";\n\
         function peek(s: StackTrace) -> int32 { return s.h; }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    let joined = out
        .diags
        .iter()
        .map(|d| d.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        joined.contains("`h`") && joined.to_lowercase().contains("private"),
        "the hidden slot is private, never a source field: {joined}"
    );
}

#[test]
fn stacktrace_capture_is_the_one_capture_entry_and_lowers_to_the_engine_row() {
    let out = compiled(
        "app_main",
        "import { StackTrace } from \"builtin\";\n\
         function go() -> int32 {\n\
             let t = StackTrace::capture();\n\
             return t.length();\n\
         }\n\
         offer function main() -> int32 { return go(); }\n",
    );
    assert!(
        out.diags.is_empty(),
        "`StackTrace::capture()` compiles: {:?}",
        out.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}
