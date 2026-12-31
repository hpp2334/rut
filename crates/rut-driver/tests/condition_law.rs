//! The exact-bool condition law: every `if` (statement, value/tail, atom),
//! `while`, and C-style `for` condition flows through the one shared
//! `compile_condition` door, which requires the exact type `bool` — no
//! truthiness coercion, no hint-only pass — and defers poison and generic
//! placeholder rows silently.

mod common;
use common as rut_vm;
use rut_vm::interp::Vm;

use rut_driver::Diag;

/// One source pkg over the auto core — the chain's graph.
fn compile(src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn msgs(ds: &[Diag]) -> Vec<String> {
    ds.iter().map(|d| d.message.clone()).collect()
}

/// compile + run `main` returning i32
fn run_main(src: &str) -> i32 {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("compile");
    let out = common::GraphOutput::from_compiled(compiled.clone());
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

fn condition_msg(ty: &str) -> String {
    format!("condition must be `boolean` — found `{ty}`; there is no truthiness coercion")
}

// ---- every non-bool kind at the if-statement site ----

#[test]
fn rejects_every_plain_non_bool_kind() {
    let cases: &[(&str, &str, &str)] = &[
        ("int32", "let n: int32 = 5;", "n"),
        ("string", "let s = \"x\";", "s"),
        ("float32", "let f: float32 = 1.0;", "f"),
        ("float64", "let d: float64 = 1.0;", "d"),
        ("int64", "let big: int64 = 1;", "big"),
        ("Array<int32>", "let arr: [int32] = [1];", "arr"),
        ("S", "let st: S = S { v: 1 };", "st"),
    ];
    for (ty, decl, name) in cases {
        let src = format!(
            "struct S {{ v: int32; }}\noffer function main() -> int32 {{\n    {decl}\n    if ({name}) {{ return 1; }}\n    return 0;\n}}\n"
        );
        let out = compile(&src);
        let ms = msgs(&out.diags);
        assert_eq!(out.diags.len(), 1, "one diag for `{ty}`: {ms:?}");
        assert_eq!(ms[0], condition_msg(ty), "message for `{ty}`");
        assert!(!ms[0].contains("emit:"), "no emit text: {ms:?}");
        let lo = src.find(&format!("({name})")).expect("condition") as u32 + 1;
        assert_eq!(
            (out.diags[0].start, out.diags[0].end),
            (lo, lo + name.len() as u32),
            "span is the condition expression for `{ty}`: {:?}",
            out.diags[0]
        );
        assert!(out.program.is_none(), "`{ty}` condition must not emit");
    }
}

#[test]
fn rejects_optional_condition() {
    let src = "offer function main() -> int32 {\n    let opt: ?int32 = nil;\n    if (opt) { return 1; }\n    return 0;\n}\n";
    let out = compile(src);
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one diag for `?int32`: {ms:?}");
    assert!(
        ms[0].contains("boolean") || ms[0].contains('!'),
        "optional condition names bool or the assert: {ms:?}"
    );
    assert!(!ms[0].contains("emit:"), "no emit text: {ms:?}");
    assert!(out.program.is_none(), "optional condition must not emit");
}

// ---- the other condition sites ----

#[test]
fn statement_if_rejects_non_bool() {
    let src = "offer function main() {\n    let n = 5;\n    if (n) { }\n}\n";
    let out = compile(src);
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one condition diag: {ms:?}");
    assert_eq!(ms[0], condition_msg("int32"), "{ms:?}");
    assert!(!ms[0].contains("emit:"), "no emit text: {ms:?}");
}

#[test]
fn if_value_and_tail_reject_non_bool() {
    // the let-bound atom
    let atom = "offer function main() -> int32 {\n    let n = 5;\n    let x = if (n) { 1 } else { 2 };\n    x\n}\n";
    let out = compile(atom);
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one condition diag (atom): {ms:?}");
    assert_eq!(ms[0], condition_msg("int32"), "{ms:?}");
    assert!(!ms[0].contains("emit:"), "no emit text: {ms:?}");

    // the function's tail if value
    let tail = "function pick(n: int32) -> int32 {\n    if (n) { 1 } else { 2 }\n}\n\noffer function main() -> int32 {\n    pick(1)\n}\n";
    let out = compile(tail);
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one condition diag (tail): {ms:?}");
    assert_eq!(ms[0], condition_msg("int32"), "{ms:?}");
    assert!(!ms[0].contains("emit:"), "no emit text: {ms:?}");

    // the literal form from the plan's vacuous pin
    let lit = "offer function main() -> int32 {\n    let x = if (3) { 1 } else { 2 };\n    x\n}\n";
    let out = compile(lit);
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one condition diag (literal): {ms:?}");
    assert_eq!(ms[0], condition_msg("int32"), "{ms:?}");
    assert!(!ms[0].contains("emit:"), "no emit text: {ms:?}");
}

#[test]
fn while_rejects_non_bool() {
    let src = "offer function main() {\n    let n = 5;\n    while (n) { }\n}\n";
    let out = compile(src);
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one condition diag: {ms:?}");
    assert_eq!(ms[0], condition_msg("int32"), "{ms:?}");
    assert!(!ms[0].contains("emit:"), "no emit text: {ms:?}");
}

#[test]
fn c_for_rejects_non_bool() {
    let src = "offer function main() {\n    let n = 5;\n    for (let i = 0; n; i += 1) { }\n}\n";
    let out = compile(src);
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "one condition diag: {ms:?}");
    assert_eq!(ms[0], condition_msg("int32"), "{ms:?}");
    assert!(!ms[0].contains("emit:"), "no emit text: {ms:?}");
}

// ---- valid controls compile and run ----

#[test]
fn bool_conditions_still_compile_and_run() {
    let v = run_main(
        "offer function main() -> int32 {\n\
         \x20   let total = 0;\n\
         \x20   if (true) { total = total + 1; }\n\
         \x20   let done = false;\n\
         \x20   if (!done) { total = total + 1; }\n\
         \x20   let i = 0;\n\
         \x20   while (i < 3) { i = i + 1; total = total + 1; }\n\
         \x20   let j = 0;\n\
         \x20   for (let k = 0; k < 3; k += 1) { j = j + 1; total = total + 1; }\n\
         \x20   total * 10 + j\n\
         }\n",
    );
    assert_eq!(v, 83);
}

// ---- poison and placeholder deferral ----

#[test]
fn poison_condition_stays_quiet() {
    let src = "offer function main() {\n    let x: Bogus = 1;\n    if (x) { }\n}\n";
    let out = compile(src);
    let ms = msgs(&out.diags);
    assert_eq!(out.diags.len(), 1, "only the unknown-type diag: {ms:?}");
    assert_eq!(ms[0], "unknown type `Bogus`", "{ms:?}");
}

#[test]
fn generic_condition_defers_to_instantiation() {
    let clean = compile(
        "export function f<T>(v: T) -> boolean {\n\
         \x20   if (v) { return true; }\n\
         \x20   return false;\n\
         }\n\n\
         offer function main() -> int32 {\n\
         \x20   return 0;\n\
         }\n",
    );
    assert!(
        clean.diags.is_empty(),
        "uncalled generic placeholder condition defers: {:?}",
        msgs(&clean.diags)
    );
    assert!(clean.program.is_some(), "the clean program emits");

    let ran = run_main(
        "function f<T>(v: T) -> boolean {\n\
         \x20   if (v) { return true; }\n\
         \x20   return false;\n\
         }\n\n\
         offer function main() -> int32 {\n\
         \x20   if (f::<boolean>(false)) { return 1; }\n\
         \x20   if (!f::<boolean>(true)) { return 2; }\n\
         \x20   return 0;\n\
         }\n",
    );
    assert_eq!(ran, 0);
}

/// A generic body's deferred condition verdict is re-checked when it is
/// instantiated with concrete types.
#[test]
fn generic_condition_instantiated_with_non_bool_diagnoses() {
    let bad = compile(
        "function f<T>(v: T) -> boolean {\n\
         \x20   if (v) { return true; }\n\
         \x20   return false;\n\
         }\n\n\
         offer function main() -> int32 {\n\
         \x20   if (f::<int32>(5)) { return 1; }\n\
         \x20   return 0;\n\
         }\n",
    );
    let ms = msgs(&bad.diags);
    assert_eq!(bad.diags.len(), 1, "one instantiation diag: {ms:?}");
    assert_eq!(ms[0], condition_msg("int32"), "{ms:?}");
    assert!(!ms[0].contains("emit:"), "no emit text: {ms:?}");
}
