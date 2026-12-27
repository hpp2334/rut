//! `builtin` is a package: the engine surface compiled once per session,
//! its rows lowered by the compiler's intrinsic table. This gate proves
//! the compiled exports — the four intrinsic structs, the codec fns,
//! `NAN` — the hidden-slot law, the source-literal ban, and the two
//! runtime contracts that moved from the engine's old builtin lanes:
//! `str::join` is a type-method and `Weak<i32>` compiles but traps in
//! `Weak::new` (the no-bound law).

mod common;

/// One source pkg over the auto builtin — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_compiler::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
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
    let hosts = common::engine_hosts(&prog);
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
        "import { StackTrace, Weak, Future, DisposalContext, \
         panic, encode_utf8, decode_utf8, decode_utf8_lossy, NAN } from \"builtin\";\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "builtin compiles clean and every public name binds: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

#[test]
fn str_join_is_a_type_method_and_runs() {
    assert_eq!(
        run_main(
            "offer function main() -> i32 {\n\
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
        run_main(
            "import { NAN } from \"builtin\";\noffer function main() -> i32 {\n    if (NAN != NAN) { return 3; }\n    return 0;\n}\n"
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
         offer function main() -> i32 { let w = Weak::new(3); return 0; }\n",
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
            "function",
            "intrinsic function f() -> i32;\noffer function main() -> i32 { return 0; }\n",
        ),
        (
            "struct",
            "intrinsic struct S { }\noffer function main() -> i32 { return 0; }\n",
        ),
        (
            "primitive",
            "intrinsic primitive str { function len(self) -> i32; }\n\
             offer function main() -> i32 { return 0; }\n",
        ),
    ] {
        let out = compiled("app_main", src);
        assert!(
            out.diags.iter().any(|d| d.msg
                == "`intrinsic` is the engine package's linkage — only `builtin` may spell it"),
            "`intrinsic {what}` in a user package must be refused: {:?}",
            out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_plain_bodyless_fn_names_the_explicit_lane() {
    // the old implicit "bodyless fn in builtin" lane is gone: a user's
    // bodyless fn is told the one spelling it could have used.
    let out = compiled(
        "app_main",
        "function f() -> i32;\noffer function main() -> i32 { return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d.msg
            == "a bodyless function is the engine's — declare it `intrinsic`, or spell a body"),
        "a plain bodyless fn carries the explicit-lane message: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

#[test]
fn retired_names_are_ordinary_unknown_names() {
    let out = compiled(
        "app_main",
        "offer function main() -> i32 { let x = Option.some(1); return 0; }\n",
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
        "import { Option } from \"builtin\";\n\
         offer function main() -> i32 { let x = Option.some(1); return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`Option` is not exported by `builtin`")),
        "diags: {:?}",
        out.diags
    );
}

#[test]
fn string_join_is_not_part_of_builtins_exports() {
    let out = compiled(
        "app_main",
        "import { string_join } from \"builtin\";\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`string_join` is not exported by `builtin`")),
        "diags: {:?}",
        out.diags
    );
}

#[test]
fn own_assert_helper_still_resolves() {
    let err = vm_for(
        "import { panic } from \"builtin\";\n\
         function assert(c: bool, m: str) { if (!c) { panic(m); } }\n\
         function check(total: i32) { assert(total == 42, \"checksum failed\"); }\n\
         offer function main() -> i32 { check(7); return 0; }\n",
    )
    .call::<_, i32>("main", ())
    .expect_err("the failing assert must trap");
    assert_eq!(err.kind, rut_vm::TrapKind::Panic);
    assert_eq!(err.msg, "checksum failed");

    let v = vm_for(
        "import { panic } from \"builtin\";\n\
         function assert(c: bool, m: str) { if (!c) { panic(m); } }\n\
         offer function main() -> i32 { assert(1 == 1, \"never\"); return 5; }\n",
    )
    .call::<_, i32>("main", ())
    .expect("run");
    assert_eq!(v, 5);
}

#[test]
fn unresolved_assert_is_an_ordinary_unknown_fn() {
    let out = compiled(
        "app_main",
        "offer function main() -> i32 { assert(1 == 1, \"fine\"); return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("unknown function `assert`")),
        "the bare assert miss carries the plain unknown-fn diag: {:?}",
        out.diags
    );
}

// ---- the intrinsic engine surface (phase 4) ----

use rut_ir::ops::Op;
use rut_ir::types::{FieldVis, TyKind, TY_OPAQUE};

fn named(p: &rut_ir::program::Program, base: &str) -> Vec<String> {
    // the one table's row walk over the linked program
    p.types
        .rows
        .iter()
        .map(|t| t.name.text.to_string())
        .filter(|n| n == base || n.starts_with(&format!("{base}<")))
        .collect()
}

#[test]
fn the_four_engine_structs_carry_one_hidden_private_opaque_slot() {
    let out = compiled(
        "app_main",
        "import { StackTrace, Weak, Future, DisposalContext } from \"builtin\";\n\
         function probe(s: StackTrace, w: Weak<i32>, f: Future<i32>, d: DisposalContext) -> i32 {\n\
             return 0;\n\
         }\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "the four engine types bind: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let p = out.program.expect("linked program");
    for base in ["StackTrace", "Weak", "Future", "DisposalContext"] {
        assert!(!named(&p, base).is_empty(), "`{base}` compiled");
    }
    for base in ["StackTrace", "Weak", "Future", "DisposalContext"] {
        // the one table's row walk; exact name first, then the generic
        // spelling `{base}<…>`
        let rows = || p.types.rows.iter();
        let row = rows()
            .find(|t| t.name.text.as_ref() == base)
            .or_else(|| rows().find(|t| t.name.text.starts_with(&format!("{base}<"))))
            .unwrap_or_else(|| panic!("`{base}` compiled"));
        let TyKind::Struct { fields } = &row.kind else {
            panic!("`{base}` is a data row: {:?}", row.kind);
        };
        assert_eq!(fields.len(), 1, "`{base}` has exactly one synthesized slot");
        assert_eq!(fields[0].name.text.as_ref(), "h");
        assert_eq!(fields[0].ty, TY_OPAQUE);
        assert_eq!(fields[0].vis, FieldVis::Private);
        assert!(!fields[0].is_const);
    }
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
         offer function main() -> i32 { let t = StackTrace { }; return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg == "an intrinsic type is minted by the engine — no source literal"),
        "`StackTrace` has no source constructor: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let out = compiled(
        "app_main",
        "import { Future } from \"builtin\";\n\
         offer function main() -> i32 { let f = Future<i32> { }; return 0; }\n",
    );
    // `Future<T>` is the engine's own type kind now — the literal dies
    // at the record-literal gate, and the pin names its exact message.
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg == "a record literal's head must be a struct or a map"),
        "`Future<i32>` has no source constructor — the record literal's gate: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

#[test]
fn the_engine_types_expose_no_source_field() {
    let out = compiled(
        "app_main",
        "import { StackTrace } from \"builtin\";\n\
         function peek(s: StackTrace) -> i32 { return s.h; }\n\
         offer function main() -> i32 { return 0; }\n",
    );
    let joined = out
        .diags
        .iter()
        .map(|d| d.msg.as_str())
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
         function go() -> i32 {\n\
             let t = StackTrace::capture();\n\
             return t.len();\n\
         }\n\
         offer function main() -> i32 { return go(); }\n",
    );
    assert!(
        out.diags.is_empty(),
        "`StackTrace::capture()` compiles: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let p = out.program.expect("linked program");
    let go = p
        .funcs
        .iter()
        .find(|f| f.name() == "go")
        .expect("go compiled");
    let called = go.code().iter().any(|op| {
        let Op::Call { func, .. } = op else {
            return false;
        };
        p.funcs
            .get(*func as usize)
            .and_then(|f| f.as_host().map(|h| h.label.as_ref()))
            .is_some_and(|id| id == "builtin:capture_stacktrace")
    });
    assert!(called, "capture lowers to the engine row: {:?}", go.code());
    assert!(
        go.code().iter().any(|op| matches!(op, Op::NewCell { .. })),
        "the returned StackTrace is minted over the hidden slot: {:?}",
        go.code()
    );
}
