//! `core` is a package: an ordinary lib compiled once per session over
//! the engine's `core_host` boundary. This gate proves the compiled
//! surface — the structs, the codec intrinsics, `NAN` — and the two
//! runtime contracts that moved from the engine's old builtin lanes:
//! `str::join` is a type-method and `Weak<i32>` compiles but traps in
//! `Weak::new` (the no-bound law).

use rut_ast::parser::Mode;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn vm_for(src: &str) -> rut_vm::interp::Vm {
    let out = compiled("app_main", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

fn run_main(src: &str) -> i32 {
    vm_for(src).call::<_, i32>("main", ()).expect("run")
}

#[test]
fn core_compiles_clean_and_exports_the_surface() {
    // every public core name binds through `use core::{ .. }`: the
    // structs, the stack snapshot pair, the codec intrinsics, and NAN
    let out = compiled(
        "app_main",
        "use core::{ StackTrace, capture_stacktrace, Weak, Future, RunContext, \
         DisposalContext, panic, encode_utf8, decode_utf8, decode_utf8_lossy, NAN };\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "core compiles clean and every public name binds: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

#[test]
fn str_join_is_a_type_method_and_runs() {
    assert_eq!(
        run_main(
            "entry fn main() -> i32 {\n\
             let s = str::join([\"a\", \"b\", \"c\"]);\n\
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
        run_main("use core::{ NAN };\nentry fn main() -> i32 {\n    if (NAN != NAN) { return 3; }\n    return 0;\n}\n"),
        3
    );
}

#[test]
fn weak_i32_compiles_and_traps_in_new() {
    // the no-bound law: `Weak<i32>` type-checks; the engine's
    // `weak_new` row traps on a non-reference referent at run time
    let err = vm_for(
        "use core::{ Weak };\n\
         entry fn main() -> i32 { let w = Weak::new(3); return 0; }\n",
    )
    .call::<_, i32>("main", ())
    .expect_err("a primitive weak referent traps");
    assert!(
        err.msg.contains("weak needs a reference type"),
        "the runtime trap names the law: {}",
        err.msg
    );
}

#[test]
fn intrinsic_is_the_engine_packages_linkage_only() {
    // THE INTRINSIC PACKAGE GATE: `intrinsic` is legal only in the
    // engine package. Every spelling is refused in a user package at
    // the same message (the constant names the package).
    for (what, src) in [
        (
            "fn",
            "intrinsic fn f() -> i32;\nentry fn main() -> i32 { return 0; }\n",
        ),
        (
            "struct",
            "intrinsic struct S { }\nentry fn main() -> i32 { return 0; }\n",
        ),
        (
            "primitive",
            "intrinsic primitive str { fn len(self) -> i32; }\n\
             entry fn main() -> i32 { return 0; }\n",
        ),
    ] {
        let out = compiled("app_main", src);
        assert!(
            out.diags.iter().any(|d| d.msg
                == "`intrinsic` is the engine package's linkage — only `core` may spell it"),
            "`intrinsic {what}` in a user package must be refused: {:?}",
            out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_plain_bodyless_fn_names_the_explicit_lane() {
    // the old implicit "bodyless fn in core" lane is gone: a user's
    // bodyless fn is told the one spelling it could have used.
    let out = compiled(
        "app_main",
        "fn f() -> i32;\nentry fn main() -> i32 { return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg
                == "a bodyless fn is the engine's — declare it `intrinsic`, or spell a body"),
        "a plain bodyless fn carries the explicit-lane message: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

#[test]
fn retired_names_are_ordinary_unknown_names() {
    let out = compiled(
        "app_main",
        "entry fn main() -> i32 { let x = Option.some(1); return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("unknown name `Option`")),
        "diags: {:?}",
        out.diags
    );

    let out = compiled(
        "app_main",
        "use core::{ Option };\n\
         entry fn main() -> i32 { let x = Option.some(1); return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`Option` is not part of `core`'s exported surface")),
        "diags: {:?}",
        out.diags
    );
}

#[test]
fn string_join_is_not_part_of_cores_surface() {
    let out = compiled(
        "app_main",
        "use core::{ string_join };\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`string_join` is not part of `core`'s exported surface")),
        "diags: {:?}",
        out.diags
    );
}

#[test]
fn own_assert_helper_still_resolves() {
    let err = vm_for(
        "use core::{ panic };\n\
         fn assert(c: bool, m: str) { if (!c) { panic(m); } }\n\
         fn check(total: i32) { assert(total == 42, \"checksum failed\"); }\n\
         entry fn main() -> i32 { check(7); return 0; }\n",
    )
    .call::<_, i32>("main", ())
    .expect_err("the failing assert must trap");
    assert_eq!(err.kind, rut_vm::TrapKind::Panic);
    assert_eq!(err.msg, "checksum failed");

    let v = vm_for(
        "use core::{ panic };\n\
         fn assert(c: bool, m: str) { if (!c) { panic(m); } }\n\
         entry fn main() -> i32 { assert(1 == 1, \"never\"); return 5; }\n",
    )
    .call::<_, i32>("main", ())
    .expect("run");
    assert_eq!(v, 5);
}

#[test]
fn unresolved_assert_is_an_ordinary_unknown_fn() {
    let out = compiled(
        "app_main",
        "entry fn main() -> i32 { assert(1 == 1, \"fine\"); return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("unknown function `assert`")),
        "the bare assert miss carries the plain unknown-fn diag: {:?}",
        out.diags
    );
}
