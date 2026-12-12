//! The `==` law: the operator asks the operand type's equality
//! contract — primitives by value, `str`/`bytes` by content, the
//! identity kinds (enum, `?T`, `opaque`, closure, interface object,
//! `nil`) by CELL IDENTITY (`Op::RefEq`). A record — `TyKind::Struct`,
//! covering structs, tuples, and the `#T` generic placeholder — has
//! NO contract: the operator is a COMPILE ERROR with ONE message,
//! no exemptions (a generic body compiles once for every `T`), no
//! lints. Quiet ONLY when the rhs is the poison type (already
//! diagnosed at its own site). The pins here hold the message, the
//! quiet rhs, and the identity kinds staying legal.

use rut_ast::parser::Mode;

/// Compile-only harness: keeps the diagnostics (the identity
/// kinds' run-time proof lives with the runtime's `same_ref`).
fn compile_program(src: &str) -> rut_driver::Compiled {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
        .expect("the module composes")
}

fn diags_of(src: &str) -> Vec<String> {
    compile_program(src)
        .graph
        .diags
        .iter()
        .map(|d| d.msg.clone())
        .collect()
}

#[test]
fn struct_eq_is_a_compile_error() {
    let ds = diags_of(
        "struct P { pub x: i32; }\n\
         entry fn main() -> bool {\n\
             let a = P { x: 1 };\n\
             let b = P { x: 1 };\n\
             return a == b;\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`==` is not defined for `P` — compare the fields yourself")),
        "the struct `==` refusal names P and points at the field-wise compare: {ds:?}"
    );
}

#[test]
fn struct_ne_is_the_same_error() {
    let ds = diags_of(
        "struct P { pub x: i32; }\n\
         entry fn main() -> bool {\n\
             let a = P { x: 1 };\n\
             let b = P { x: 2 };\n\
             return a != b;\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`==` is not defined for `P` — compare the fields yourself")),
        "`!=` gives the one message too: {ds:?}"
    );
}

#[test]
fn tuple_eq_is_a_compile_error() {
    let ds = diags_of(
        "entry fn main() -> bool {\n\
             let a = (1, 2);\n\
             let b = (1, 2);\n\
             return a == b;\n\
         }\n",
    );
    // the tuple row's printed name is not pinned — assert the
    // stable halves of the one message only
    assert!(
        ds.iter()
            .any(|d| d.contains("`==` is not defined for")
                && d.contains("compare the fields yourself")),
        "the tuple `==` refusal carries the one message: {ds:?}"
    );
}

#[test]
fn generic_param_eq_is_a_compile_error() {
    // the body compiles once for EVERY T (each materialization asks
    // its own T's contract) — a live call is what compiles it (a
    // dead fn never reaches the compiler), so the refusal pins both
    // call shapes: the record-T instantiation refuses with the one
    // message; exempting it would let the RefEq copy ride
    // materialization silently
    let ds = diags_of(
        "struct P { pub x: i32; }\n\
         fn f<T>(a: T, b: T) -> bool { return a == b; }\n\
         entry fn main() -> bool {\n\
             let p = P { x: 1 };\n\
             let q = P { x: 2 };\n\
             return f<P>(p, q);\n\
         }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("`==` is not defined for `P`")
            && d.contains("compare the fields yourself")),
        "the record-T materialization refuses with the one message: {ds:?}"
    );
    // the inferred spelling rides the same refusal
    let ds2 = diags_of(
        "struct P { pub x: i32; }\n\
         fn f<T>(a: T, b: T) -> bool { return a == b; }\n\
         entry fn main() -> bool {\n\
             let p = P { x: 1 };\n\
             let q = P { x: 2 };\n\
             return f(p, q);\n\
         }\n",
    );
    assert!(
        ds2.iter()
            .any(|d| d.contains("`==` is not defined for `P`")),
        "inference lands on the same refusal: {ds2:?}"
    );
}

#[test]
fn a_poison_rhs_is_quiet() {
    let ds = diags_of(
        "struct P { pub x: i32; }\n\
         entry fn main() -> bool {\n\
             let p = P { x: 1 };\n\
             return p == bogus;\n\
         }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("unknown name `bogus`")),
        "the unknown name is diagnosed at its own site: {ds:?}"
    );
    assert!(
        !ds.iter().any(|d| d.contains("`==` is not defined")),
        "the poison rhs is quiet — no second `==` error: {ds:?}"
    );
}

#[test]
fn the_identity_kinds_stay_legal() {
    let ds = diags_of(
        "enum Light { Green, Yellow, Red }\n\
         entry fn main() -> bool {\n\
             let g = Light::Green == Light::Green;\n\
             let m: ?i32 = nil;\n\
             let n = m == nil;\n\
             let a: ?i32 = 5;\n\
             let b: ?i32 = 5;\n\
             let both = a == b;\n\
             let o = opaque(1);\n\
             let o2 = o;\n\
             return g && n && both && (o == o2);\n\
         }\n",
    );
    assert!(
        ds.is_empty(),
        "the identity kinds ride the cell compare legally: {ds:?}"
    );
}
